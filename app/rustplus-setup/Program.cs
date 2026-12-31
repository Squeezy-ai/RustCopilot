using System.Diagnostics;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Threading.Channels;
using Microsoft.Extensions.Logging;
using Microsoft.Win32;
using RustPlusApi.Fcm.Data;
using RustPlusApi.Fcm.Registration;
using RustPlusApi.Fcm.Registration.Steps;

namespace RustCopilot.RustPlusSetup;

internal sealed record StoredRegistration(Credentials Credentials, string SteamId, string? SteamAuthToken = null);
internal sealed class SetupException(string message) : Exception(message);

internal static class Program
{
    private sealed class SetupLoggerFactory : ILoggerFactory
    {
        public ILogger CreateLogger(string categoryName) => new SetupLogger(categoryName);
        public void AddProvider(ILoggerProvider provider) { }
        public void Dispose() { }
    }

    private sealed class SetupLogger(string categoryName) : ILogger
    {
        public IDisposable? BeginScope<TState>(TState state) where TState : notnull => EmptyScope.Instance;

        public bool IsEnabled(LogLevel logLevel) => logLevel >= LogLevel.Warning;

        public void Log<TState>(
            LogLevel logLevel,
            EventId eventId,
            TState state,
            Exception? exception,
            Func<TState, Exception?, string> formatter)
            where TState : notnull
        {
            if (!IsEnabled(logLevel))
                return;

            // Event names/categories are safe diagnostic metadata. Do not format state or exception:
            // upstream payloads and transport errors may contain credential material.
            Emit("fcm_diagnostic", new
            {
                level = logLevel.ToString(),
                category = categoryName,
                eventName = eventId.Name ?? "unknown",
                eventId = eventId.Id,
            });
        }
    }

    private sealed class EmptyScope : IDisposable
    {
        public static readonly EmptyScope Instance = new();
        public void Dispose() { }
    }

    private static readonly byte[] Entropy = Encoding.UTF8.GetBytes("RustCopilotPro-FCM-v1");
    private const string CancelCommand = "__RUSTCOPILOT_CANCEL_SETUP__";
    private static readonly Channel<string> InputLines = Channel.CreateUnbounded<string>();
    private static readonly JsonSerializerOptions JsonOptions = new() { PropertyNamingPolicy = JsonNamingPolicy.CamelCase };
    private static string _stage = "Запуск";
    private static string? _lastLoginUrl;

    private static void Emit(string type, object payload)
    {
        // stdout is a machine-readable NDJSON channel. Use LF only so the Rust
        // side (BufReader::lines) does not keep a trailing CR that could break
        // JSON parsing on some readers. Never write secrets to stderr/logs.
        Console.Out.Write(JsonSerializer.Serialize(new { type, payload }, JsonOptions));
        Console.Out.Write("\n");
        Console.Out.Flush();
    }

    private const string ProtocolKeyPath = @"Software\Classes\rust-plus";
    private const string CaptureFileName = "rustplus-auth-address.dat";

    /// <summary>Registry values replaced while the login runs, restored afterwards.</summary>
    private sealed record ProtocolHandlerBackup(bool KeyExisted, string? DefaultValue, string? CommandValue);

    private static string ResolveStateDir(string[] args)
    {
        var index = Array.IndexOf(args, "--state-dir");
        return index >= 0 && index + 1 < args.Length
            ? Path.GetFullPath(args[index + 1])
            : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "RustCopilotPro");
    }

    private static string CapturePath(string stateDir) => Path.Combine(stateDir, CaptureFileName);

    /// <summary>
    /// Lets Windows hand the rust-plus:// address to the helper. This is how the login
    /// result comes back from the user's own browser window: no paste, no second window.
    /// </summary>
    private static ProtocolHandlerBackup? RegisterProtocolHandler(string stateDir)
    {
        try
        {
            var helper = Environment.ProcessPath ?? Process.GetCurrentProcess().MainModule?.FileName;
            if (string.IsNullOrWhiteSpace(helper))
                return null;

            using var root = Registry.CurrentUser.CreateSubKey(ProtocolKeyPath, writable: true);
            if (root is null)
                return null;

            var keyExisted = root.ValueCount > 0 || root.SubKeyCount > 0;
            var previousDefault = root.GetValue(null) as string;

            using var command = root.CreateSubKey(@"shell\open\command", writable: true);
            if (command is null)
                return null;
            var previousCommand = command.GetValue(null) as string;

            root.SetValue(null, "URL:Rust+ helper");
            root.SetValue("URL Protocol", string.Empty);
            command.SetValue(null, $"\"{helper}\" --capture-url \"%1\" --state-dir \"{stateDir}\"");
            return new ProtocolHandlerBackup(keyExisted, previousDefault, previousCommand);
        }
        catch (Exception ex) when (ex is System.Security.SecurityException or UnauthorizedAccessException or IOException)
        {
            // Without the handler the field for the return address still works.
            return null;
        }
    }

    private static void RestoreProtocolHandler(ProtocolHandlerBackup? backup)
    {
        if (backup is null)
            return;

        try
        {
            if (backup.CommandValue is null && !backup.KeyExisted)
            {
                // The scheme was free before the login: leave nothing behind.
                Registry.CurrentUser.DeleteSubKeyTree(ProtocolKeyPath, throwOnMissingSubKey: false);
                return;
            }

            if (backup.CommandValue is not null)
            {
                using var command = Registry.CurrentUser.OpenSubKey(
                    ProtocolKeyPath + @"\shell\open\command", writable: true);
                command?.SetValue(null, backup.CommandValue);
            }

            using var root = Registry.CurrentUser.OpenSubKey(ProtocolKeyPath, writable: true);
            if (backup.DefaultValue is not null)
                root?.SetValue(null, backup.DefaultValue);
        }
        catch (Exception ex) when (ex is System.Security.SecurityException or UnauthorizedAccessException or IOException)
        {
            // Restoring is best-effort: the official Rust+ app writes its own handler.
        }
    }

    /// <summary>Second helper instance: the browser asked Windows to open rust-plus://.</summary>
    private static int CaptureAddress(string[] args)
    {
        var index = Array.IndexOf(args, "--capture-url");
        if (index < 0 || index + 1 >= args.Length)
            return 1;

        var address = args[index + 1].Trim();
        if (!address.StartsWith("rust-plus://rust-auth-session", StringComparison.OrdinalIgnoreCase))
            return 1;

        var stateDir = ResolveStateDir(args);
        Directory.CreateDirectory(stateDir);
        var path = CapturePath(stateDir);
        var temporaryPath = path + ".tmp";
        // No BOM: the address must start with "rust-plus://" byte for byte.
        File.WriteAllText(temporaryPath, address, new UTF8Encoding(false));
        File.Move(temporaryPath, path, overwrite: true);
        return 0;
    }

    /// <summary>Waits for the browser hand-over, or for a pasted address from the UI.</summary>
    private static async Task<string> WaitForBrowserAddressAsync(string stateDir, CancellationToken cancellationToken)
    {
        var capturePath = CapturePath(stateDir);
        Task<string>? pendingInput = null;

        while (true)
        {
            cancellationToken.ThrowIfCancellationRequested();
            pendingInput ??= InputLines.Reader.ReadAsync(cancellationToken).AsTask();

            if (File.Exists(capturePath))
            {
                var address = string.Empty;
                try
                {
                    address = File.ReadAllText(capturePath, Encoding.UTF8).Trim();
                    File.Delete(capturePath);
                }
                catch (IOException)
                {
                    // The other instance is still finishing the write: try again.
                }

                if (address.Length > 0)
                    return address;
            }

            var delay = Task.Delay(TimeSpan.FromMilliseconds(500), cancellationToken);
            if (await Task.WhenAny(pendingInput, delay) == pendingInput)
            {
                var line = await pendingInput;
                pendingInput = null;
                if (!string.IsNullOrWhiteSpace(line))
                    return line;
            }
        }
    }

    /// <summary>Chromium-family executables that can be driven over the DevTools protocol.</summary>
    private static readonly string[] ChromiumExecutableNames =
    [
        "chrome.exe", "msedge.exe", "brave.exe", "chromium.exe", "thorium.exe", "vivaldi.exe",
    ];

    private const string DefaultBrowserUserChoicePath =
        @"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\http\UserChoice";

    /// <summary>
    /// Finds a Chromium browser the registration library does not look for by itself (Thorium,
    /// Chromium, Vivaldi), so it can drive the login and read the rust-plus:// answer itself. The
    /// paste fallback is used only when there is no such browser.
    /// </summary>
    /// <param name="fileExists">File probe.</param>
    /// <param name="getFolderPath">Well-known folder probe.</param>
    /// <param name="defaultBrowserCommand">The command Windows runs for http links, if any.</param>
    /// <returns>Absolute executable path, or null when nothing usable is installed.</returns>
    internal static string? ResolveChromiumBrowserPath(
        Func<string, bool> fileExists,
        Func<Environment.SpecialFolder, string> getFolderPath,
        string? defaultBrowserCommand)
    {
        var candidates = new List<string>();

        // The browser Windows opens for links is the one the user actually has; use it when it
        // is a Chromium build the library can drive (for example Thorium).
        var defaultExecutable = ExtractExecutable(defaultBrowserCommand);
        if (defaultExecutable is not null && IsChromiumExecutable(defaultExecutable))
            candidates.Add(defaultExecutable);

        var local = getFolderPath(Environment.SpecialFolder.LocalApplicationData);
        if (!string.IsNullOrEmpty(local))
        {
            candidates.Add(Path.Combine(local, @"Thorium\Application\thorium.exe"));
            candidates.Add(Path.Combine(local, @"Chromium\Application\chrome.exe"));
            candidates.Add(Path.Combine(local, @"Vivaldi\Application\vivaldi.exe"));
        }

        return candidates.FirstOrDefault(fileExists);
    }

    /// <summary>The executable named at the start of a registry command, or null.</summary>
    internal static string? ExtractExecutable(string? command)
    {
        if (string.IsNullOrWhiteSpace(command))
            return null;

        var text = command.Trim();
        if (text[0] == '"')
        {
            var end = text.IndexOf('"', 1);
            return end > 1 ? text[1..end] : null;
        }

        var extension = text.IndexOf(".exe", StringComparison.OrdinalIgnoreCase);
        return extension > 0 ? text[..(extension + 4)] : null;
    }

    internal static bool IsChromiumExecutable(string path) =>
        ChromiumExecutableNames.Contains(Path.GetFileName(path), StringComparer.OrdinalIgnoreCase);

    private static string? ReadDefaultBrowserCommand()
    {
        try
        {
            using var userChoice = Registry.CurrentUser.OpenSubKey(DefaultBrowserUserChoicePath);
            if (userChoice?.GetValue("ProgId") is not string progId || string.IsNullOrWhiteSpace(progId))
                return null;

            foreach (var hive in new[] { Registry.CurrentUser, Registry.LocalMachine })
            {
                using var command = hive.OpenSubKey($@"Software\Classes\{progId}\shell\open\command");
                if (command?.GetValue(null) is string value && !string.IsNullOrWhiteSpace(value))
                    return value;
            }
        }
        catch (Exception ex) when (ex is System.Security.SecurityException or UnauthorizedAccessException or IOException)
        {
            // The paste fallback still works without the default browser.
        }

        return null;
    }

    private static string? FindChromiumBrowserPath()
    {
        var configured = Environment.GetEnvironmentVariable("RUSTCOPILOT_BROWSER_PATH");
        if (!string.IsNullOrWhiteSpace(configured) && File.Exists(configured))
            return Path.GetFullPath(configured);

        return ResolveChromiumBrowserPath(File.Exists, Environment.GetFolderPath, ReadDefaultBrowserCommand());
    }

    private const string CookiesSeedMarker = "steam-cookies-seeded.flag";

    /// <summary>The user data folder of a Chromium browser, from its executable path
    /// (<c>...\&lt;Browser&gt;\Application\browser.exe</c> → <c>...\&lt;Browser&gt;\User Data</c>).</summary>
    private static string? BrowserUserDataDir(string? browserPath)
    {
        if (string.IsNullOrWhiteSpace(browserPath))
            return null;
        var exeDir = Path.GetDirectoryName(browserPath);
        if (string.IsNullOrWhiteSpace(exeDir))
            return null;
        var productDir = Path.GetDirectoryName(exeDir);
        if (string.IsNullOrWhiteSpace(productDir))
            return null;
        var userData = Path.Combine(productDir, "User Data");
        return Directory.Exists(userData) ? userData : null;
    }

    /// <summary>
    /// Seeds the login browser profile with the cookies of the user's main browser
    /// (Local State holds the cookie key, Cookies holds the encrypted session). The
    /// login window then opens already signed in to Steam. Runs once per login
    /// profile: a marker file stops later runs from overwriting a session the user
    /// has already signed in with.
    /// </summary>
    private static void SeedSteamCookies(string? browserPath, string loginProfileDir)
    {
        try
        {
            var marker = Path.Combine(loginProfileDir, CookiesSeedMarker);
            if (File.Exists(marker))
                return;

            var userData = BrowserUserDataDir(browserPath);
            if (userData is null)
                return;

            var sourceCookies = Path.Combine(userData, "Default", "Network", "Cookies");
            if (!File.Exists(sourceCookies))
                return;

            var targetNetwork = Path.Combine(loginProfileDir, "Default", "Network");
            Directory.CreateDirectory(targetNetwork);

            // Local State holds the key that decrypts the cookie database; both must
            // come from the same profile, or the copied cookies cannot be read.
            var sourceState = Path.Combine(userData, "Local State");
            if (File.Exists(sourceState))
                File.Copy(sourceState, Path.Combine(loginProfileDir, "Local State"), overwrite: true);

            var targetCookies = Path.Combine(targetNetwork, "Cookies");
            File.Copy(sourceCookies, targetCookies, overwrite: true);
            var sourceJournal = sourceCookies + "-journal";
            if (File.Exists(sourceJournal))
                File.Copy(sourceJournal, targetCookies + "-journal", overwrite: true);

            File.WriteAllText(marker, DateTimeOffset.UtcNow.ToString("O"));
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or System.Security.SecurityException)
        {
            // Without the copied cookies the login window just asks to sign in to Steam.
        }
    }

    private static bool TryOpenInDefaultBrowser(string url)
    {
        try
        {
            // UseShellExecute opens the URL in whatever the user set as default browser.
            var process = Process.Start(new ProcessStartInfo(url) { UseShellExecute = true });
            return process is not null;
        }
        catch
        {
            // Opening the browser is best-effort; the URL is also shown in the UI.
            return false;
        }
    }

    private static void Status(string stage, string message)
    {
        _stage = stage;
        Emit("status", new { stage, message });
    }

    /// <summary>Google endpoints sometimes reset the TLS handshake mid-way. Those failures are
    /// transient, so a network step is retried a few times with a short pause before giving up.</summary>
    private static bool IsTransientNetworkError(Exception ex, CancellationToken cancellationToken)
    {
        if (cancellationToken.IsCancellationRequested)
            return false;
        return ex is HttpRequestException or IOException or SocketException
            || (ex is TaskCanceledException && !cancellationToken.IsCancellationRequested);
    }

    private static async Task<T> RetryTransientAsync<T>(
        string stage,
        string waitMessage,
        Func<Task<T>> action,
        CancellationToken cancellationToken,
        int maxAttempts = 6)
    {
        for (var attempt = 1; ; attempt++)
        {
            try
            {
                return await action();
            }
            catch (Exception ex) when (attempt < maxAttempts && IsTransientNetworkError(ex, cancellationToken))
            {
                Status(stage, $"{waitMessage} Сетевая ошибка, повторная попытка {attempt + 1}/{maxAttempts}…");
                await Task.Delay(TimeSpan.FromSeconds(Math.Min(8, attempt * 2)), cancellationToken);
            }
        }
    }

    private static string StatePath(string stateDir) => Path.Combine(stateDir, "rustplus-fcm.dat");

    private static void SaveRegistration(string stateDir, Credentials credentials, ulong steamId, string steamAuthToken)
    {
        if (string.IsNullOrWhiteSpace(steamAuthToken))
            throw new SetupException("Steam не вернул Rust+ Auth Token. Повтори вход через Steam.");

        Directory.CreateDirectory(stateDir);
        var json = JsonSerializer.Serialize(new StoredRegistration(credentials, steamId.ToString(), steamAuthToken), JsonOptions);
        var protectedBytes = ProtectedData.Protect(Encoding.UTF8.GetBytes(json), Entropy, DataProtectionScope.CurrentUser);
        var path = StatePath(stateDir);
        var temporaryPath = path + ".tmp";
        try
        {
            File.WriteAllBytes(temporaryPath, protectedBytes);
            File.Move(temporaryPath, path, overwrite: true);
        }
        finally
        {
            if (File.Exists(temporaryPath))
                File.Delete(temporaryPath);
        }
    }

    private static bool IsExpiredAuthToken(string? token)
    {
        if (string.IsNullOrWhiteSpace(token))
            return false;

        var parts = token.Split('.');
        if (parts.Length < 2)
            return false;

        try
        {
            var payload = parts[1].Replace('-', '+').Replace('_', '/');
            payload += new string('=', (4 - payload.Length % 4) % 4);
            using var document = JsonDocument.Parse(Convert.FromBase64String(payload));
            if (!document.RootElement.TryGetProperty("exp", out var expiresAt) ||
                !expiresAt.TryGetInt64(out var unixSeconds))
                return false;

            return unixSeconds <= DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        }
        catch (FormatException)
        {
            return false;
        }
        catch (JsonException)
        {
            return false;
        }
    }

    private static StoredRegistration LoadRegistration(string stateDir)
    {
        var path = StatePath(stateDir);
        if (!File.Exists(path))
            throw new InvalidOperationException("Сначала выполните полную настройку Rust+ через Steam.");
        var protectedBytes = File.ReadAllBytes(path);
        var json = Encoding.UTF8.GetString(ProtectedData.Unprotect(protectedBytes, Entropy, DataProtectionScope.CurrentUser));
        return JsonSerializer.Deserialize<StoredRegistration>(json, JsonOptions)
            ?? throw new InvalidOperationException("Не удалось прочитать сохранённую регистрацию Rust+.");
    }

    private static async Task<int> DiagnoseAsync(CancellationToken cancellationToken)
    {
        Status("network", "Проверяю доступность служб Steam, Google FCM, Expo и Facepunch…");
        var endpoints = new (string Host, int Port, string Label)[]
        {
            ("steamcommunity.com", 443, "Steam login"),
            ("firebaseinstallations.googleapis.com", 443, "Firebase registration"),
            ("exp.host", 443, "Expo push registration"),
            ("mtalk.google.com", 5228, "Google FCM push channel"),
            ("companion-rust.facepunch.com", 443, "Facepunch Companion"),
        };

        var results = new List<object>();
        foreach (var endpoint in endpoints)
        {
            cancellationToken.ThrowIfCancellationRequested();
            var timer = System.Diagnostics.Stopwatch.StartNew();
            try
            {
                using var client = new TcpClient();
                using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
                timeout.CancelAfter(TimeSpan.FromSeconds(5));
                await client.ConnectAsync(endpoint.Host, endpoint.Port, timeout.Token);
                timer.Stop();
                results.Add(new { host = endpoint.Host, port = endpoint.Port, label = endpoint.Label, ok = true, elapsedMs = timer.ElapsedMilliseconds, message = "TCP доступен" });
            }
            catch (Exception ex) when (ex is SocketException or OperationCanceledException or IOException)
            {
                timer.Stop();
                var message = ex is OperationCanceledException && !cancellationToken.IsCancellationRequested
                    ? "Тайм-аут соединения"
                    : ex is SocketException socket ? socket.SocketErrorCode.ToString() : "Соединение не установлено";
                results.Add(new { host = endpoint.Host, port = endpoint.Port, label = endpoint.Label, ok = false, elapsedMs = timer.ElapsedMilliseconds, message });
            }
            Emit("diagnostic", results[^1]);
        }

        var failed = results.Count(x => x.GetType().GetProperty("ok")?.GetValue(x) as bool? == false);
        Emit("diagnostics_complete", new { total = results.Count, failed });
        return 0; // A blocked diagnostic port is a warning, not proof the API is unusable.
    }

    private static async Task EmitPairingAsync(
        Credentials credentials,
        string steamId,
        string? authToken,
        string stateDir,
        CancellationToken cancellationToken)
    {
        const string pairingWaitMessage = "Ожидаю уведомление о сопряжении. Открой Rust, зайди на сервер и выбери «Pair with Server» в меню Rust+.";
        Status("pairing", pairingWaitMessage);
        using var loggerFactory = new SetupLoggerFactory();
        // Every listener starts as a new process, and without the ids of the pushes
        // it has already delivered Google replays them at each new connection: the
        // same pairing would arrive forever, one process after another.
        var persistentIds = LoadPersistentIds(stateDir);
        ServerPairing pairing;
        const int maxAttempts = 6;
        for (var attempt = 1; ; attempt++)
        {
            using var listener = new PairingListener(credentials, persistentIds, loggerFactory: loggerFactory);
            listener.Listening += (_, _) =>
                Status("listening", "Канал уведомлений подключён. Теперь нажми «Pair with Server» в Rust.");
            listener.Stopped += (_, _) => SavePersistentIds(stateDir, persistentIds);
            try
            {
                pairing = await listener.WaitForServerPairingAsync(cancellationToken);
                break;
            }
            catch (Exception ex) when (attempt < maxAttempts && IsTransientNetworkError(ex, cancellationToken))
            {
                // A reset TLS handshake on check-in/MCS connect is not a failed pairing:
                // start a fresh listener instead of dropping the wait.
                Status("pairing", $"{pairingWaitMessage} Сетевая ошибка, повторная попытка {attempt + 1}/{maxAttempts}…");
                await Task.Delay(TimeSpan.FromSeconds(Math.Min(8, attempt * 2)), cancellationToken);
            }
        }
        SavePersistentIds(stateDir, persistentIds);
        if (pairing.ServerId == Guid.Empty)
            throw new InvalidOperationException("Уведомление получено, но Facepunch не передал Server ID. Повтори сопряжение.");
        if (pairing.PlayerId.ToString() != steamId)
            throw new InvalidOperationException("Сервер прислал другой SteamID. Проверь, что Rust запущен под тем же аккаунтом Steam.");

        Emit("paired", new
        {
            ip = pairing.Ip,
            port = pairing.Port,
            playerId = pairing.PlayerId.ToString(),
            playerToken = pairing.PlayerToken,
            serverId = pairing.ServerId.ToString("D"),
            name = pairing.Name,
            steamAuthToken = authToken,
        });
    }

    private const string PersistentIdsFileName = "rustplus-fcm-ids.json";
    private const int MaxPersistentIds = 500;

    private static string PersistentIdsPath(string stateDir) => Path.Combine(stateDir, PersistentIdsFileName);

    /// <summary>Ids of the pushes that were already handed to the app, oldest first.</summary>
    private static List<string> LoadPersistentIds(string stateDir)
    {
        try
        {
            var path = PersistentIdsPath(stateDir);
            if (!File.Exists(path))
                return [];
            var ids = JsonSerializer.Deserialize<string[]>(File.ReadAllText(path)) ?? [];
            return ids.Where(id => !string.IsNullOrWhiteSpace(id)).ToList();
        }
        catch (Exception ex) when (ex is IOException or JsonException or UnauthorizedAccessException)
        {
            return [];
        }
    }

    private static void SavePersistentIds(string stateDir, List<string> ids)
    {
        try
        {
            var recent = ids.Skip(Math.Max(0, ids.Count - MaxPersistentIds)).ToArray();
            var path = PersistentIdsPath(stateDir);
            File.WriteAllText(path + ".tmp", JsonSerializer.Serialize(recent));
            File.Move(path + ".tmp", path, overwrite: true);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            // Without the saved ids the push is delivered again; the app ignores a
            // pairing it already has, so this only costs one extra notification.
        }
    }

    private static async Task<int> RunAsync(string[] args, CancellationToken cancellationToken)
    {
        // Windows starts us with the rust-plus:// address when the browser hands it over.
        if (Array.IndexOf(args, "--capture-url") >= 0)
            return CaptureAddress(args);

        var mode = args.FirstOrDefault(x => x.StartsWith("--", StringComparison.Ordinal)) ?? "--setup";
        var stateDir = ResolveStateDir(args);

        if (mode == "--diagnose")
            return await DiagnoseAsync(cancellationToken);

        if (mode == "--pair-existing")
        {
            Status("loading", "Загружаю сохранённую регистрацию Rust+…");
            var stored = LoadRegistration(stateDir);
            if (IsExpiredAuthToken(stored.SteamAuthToken))
                throw new SetupException("Steam Rust+ Auth Token истёк. Нажми «Настроить Rust+ через Steam», чтобы обновить авторизацию.");
            await EmitPairingAsync(stored.Credentials, stored.SteamId, stored.SteamAuthToken, stateDir, cancellationToken);
            return 0;
        }

        if (mode != "--setup")
            throw new ArgumentException("Неизвестный режим помощника Rust+.");

        Status("gcm", "Шаг 1/3: регистрирую виртуальное Android-устройство в Google FCM…");
        var capturePath = CapturePath(stateDir);
        if (File.Exists(capturePath))
            File.Delete(capturePath);

        // Make the browser able to return the login result by itself.
        var protocolBackup = RegisterProtocolHandler(stateDir);

        // Keep one persistent browser profile per browser: the login window then opens already
        // signed in to Steam (remembered cookies), so only "Sign in" is left to click.
        var browserPath = FindChromiumBrowserPath();
        var profileLeaf = string.IsNullOrWhiteSpace(browserPath)
            ? "steam-login-profile"
            : "steam-login-profile-" + Path.GetFileNameWithoutExtension(browserPath).ToLowerInvariant();
        var loginProfileDir = Path.Combine(stateDir, profileLeaf);
        Environment.SetEnvironmentVariable(
            "RUSTCOPILOT_STEAM_PROFILE_DIR",
            loginProfileDir);
        // One-time: copy Steam cookies from the user's main browser profile so the
        // login window opens already signed in to Steam.
        SeedSteamCookies(browserPath, loginProfileDir);

        var registration = new FcmRegistration
        {
            SteamLoginOptions = new SteamLoginOptions
            {
                // A Chromium browser the library can drive reads the rust-plus:// answer itself,
                // so the login needs nothing from the user beyond signing in to Steam. Only when
                // there is no such browser does the library call ReadPastedAddress below.
                BrowserPath = browserPath,
                ReadPastedAddress = async (reason, ct) =>
                {
                    var opened = !string.IsNullOrWhiteSpace(_lastLoginUrl) &&
                        TryOpenInDefaultBrowser(_lastLoginUrl!);

                    var reasonText = opened
                        ? "Открыл страницу входа Steam в твоём браузере. Если окно не появилось, открой ссылку выше вручную."
                        : "Не смог открыть браузер сам. Открой ссылку выше в любом браузере.";

                    var instructions =
                        "1. Войди в аккаунт Steam и подтверди Steam Guard, если попросит.\n" +
                        "2. После входа браузер спросит, открыть ли приложение RustCopilot. Нажми «Открыть» — дальше вход завершится сам.\n" +
                        "3. Если вопроса не было: нажми F12, открой вкладку Network, включи «Keep log», повтори вход, найди запрос rust-auth-session, нажми на него правой кнопкой, выбери «Copy link address» и вставь адрес в поле ниже.";

                    Emit("manual_login_required", new
                    {
                        opened,
                        loginUrl = _lastLoginUrl,
                        instructions,
                        reasonText,
                        automaticReturn = protocolBackup is not null,
                    });

                    // Hint for the case when the site never asks for the app.
                    var stageAtStart = _stage;
                    _ = Task.Run(async () =>
                    {
                        try
                        {
                            await Task.Delay(TimeSpan.FromSeconds(60), ct);
                        }
                        catch (OperationCanceledException)
                        {
                            return;
                        }

                        if (_stage == stageAtStart)
                            Status("steam-wait", "Всё ещё жду ответа браузера. Если после входа открылся только сайт Rust+ без вопроса про приложение — вставь адрес из F12 в поле «Адрес возврата Steam».");
                    });

                    return await WaitForBrowserAddressAsync(stateDir, ct);
                },
            },
        };

        var credentials = await RetryTransientAsync(
            "gcm",
            "Шаг 1/3: регистрирую виртуальное Android-устройство в Google FCM…",
            () => registration.AcquireCredentialsAsync(cancellationToken),
            cancellationToken);

        Status("steam", "Шаг 2/3: открываю браузер. Если Steam уже помнит аккаунт — просто нажми «Войти», иначе войди в аккаунт и подтверди Steam Guard.");
        try
        {
            var steamLogin = await registration.RegisterWithRustPlusAsync(
                credentials,
                onLoginUrl: url =>
                {
                    _lastLoginUrl = url;
                    Emit("login_url", new { url });
                },
                cancellationToken: cancellationToken);

            SaveRegistration(stateDir, credentials, steamLogin.SteamId, steamLogin.Token);
            Status("registered", "Устройство Rust+ зарегистрировано. Сохранил FCM-данные с защитой Windows DPAPI.");

            await EmitPairingAsync(credentials, steamLogin.SteamId.ToString(), steamLogin.Token, stateDir, cancellationToken);
            return 0;
        }
        finally
        {
            // Put back the handler the user had before (for example the official Rust+ app).
            RestoreProtocolHandler(protocolBackup);
        }
    }

    private static async Task PumpInputAsync(CancellationTokenSource cancellation)
    {
        try
        {
            while (true)
            {
                var line = await Console.In.ReadLineAsync();
                if (line is null)
                {
                    // The app that started us is gone: its end of the pipe is closed.
                    // A listener left behind would keep receiving pairing pushes
                    // meant for the next instance of the app.
                    cancellation.Cancel();
                    break;
                }
                if (string.Equals(line, CancelCommand, StringComparison.Ordinal))
                {
                    cancellation.Cancel();
                    break;
                }

                await InputLines.Writer.WriteAsync(line);
            }
        }
        catch (IOException)
        {
            // The parent process closed the pipe while the helper was shutting down.
        }
        finally
        {
            InputLines.Writer.TryComplete();
        }
    }

    public static async Task<int> Main(string[] args)
    {
        using var cts = new CancellationTokenSource();
        Console.CancelKeyPress += (_, e) =>
        {
            e.Cancel = true;
            cts.Cancel();
        };
        _ = Task.Run(() => PumpInputAsync(cts));

        try
        {
            return await RunAsync(args, cts.Token);
        }
        catch (OperationCanceledException) when (cts.IsCancellationRequested)
        {
            Emit("cancelled", new { message = "Настройка отменена." });
            return 2;
        }
        catch (SetupException ex)
        {
            Emit("error", new { stage = _stage, message = ex.Message });
            return 1;
        }
        catch (Exception ex)
        {
            // Do not surface raw exception data: upstream HTTP errors may contain credential material.
            Emit("error", new
            {
                stage = _stage,
                message = $"Не удалось выполнить этап «{_stage}» ({ex.GetType().Name}). Проверь подключение к сети и повтори попытку.",
            });
            return 1;
        }
    }
}
