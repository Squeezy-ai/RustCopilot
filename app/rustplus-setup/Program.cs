using System.Net.Sockets;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Threading.Channels;
using Microsoft.Extensions.Logging;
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

    private static void Emit(string type, object payload)
    {
        // stdout is a machine-readable NDJSON channel. Use LF only so the Rust
        // side (BufReader::lines) does not keep a trailing CR that could break
        // JSON parsing on some readers. Never write secrets to stderr/logs.
        Console.Out.Write(JsonSerializer.Serialize(new { type, payload }, JsonOptions));
        Console.Out.Write("\n");
        Console.Out.Flush();
    }

    private static void Status(string stage, string message)
    {
        _stage = stage;
        Emit("status", new { stage, message });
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
        CancellationToken cancellationToken)
    {
        Status("pairing", "Ожидаю уведомление о сопряжении. Открой Rust, зайди на сервер и выбери «Pair with Server» в меню Rust+.");
        using var loggerFactory = new SetupLoggerFactory();
        using var listener = new PairingListener(credentials, loggerFactory: loggerFactory);
        listener.Listening += (_, _) =>
            Status("listening", "Канал уведомлений подключён. Теперь нажми «Pair with Server» в Rust.");
        var pairing = await listener.WaitForServerPairingAsync(cancellationToken);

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

    private static async Task<int> RunAsync(string[] args, CancellationToken cancellationToken)
    {
        var mode = args.FirstOrDefault(x => x.StartsWith("--", StringComparison.Ordinal)) ?? "--setup";
        var stateIndex = Array.IndexOf(args, "--state-dir");
        var stateDir = stateIndex >= 0 && stateIndex + 1 < args.Length
            ? Path.GetFullPath(args[stateIndex + 1])
            : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "RustCopilotPro");

        if (mode == "--diagnose")
            return await DiagnoseAsync(cancellationToken);

        if (mode == "--pair-existing")
        {
            Status("loading", "Загружаю сохранённую регистрацию Rust+…");
            var stored = LoadRegistration(stateDir);
            if (IsExpiredAuthToken(stored.SteamAuthToken))
                throw new SetupException("Steam Rust+ Auth Token истёк. Нажми «Настроить Rust+ через Steam», чтобы обновить авторизацию.");
            await EmitPairingAsync(stored.Credentials, stored.SteamId, stored.SteamAuthToken, cancellationToken);
            return 0;
        }

        if (mode != "--setup")
            throw new ArgumentException("Неизвестный режим помощника Rust+.");

        Status("gcm", "Шаг 1/3: регистрирую виртуальное Android-устройство в Google FCM…");
        var registration = new FcmRegistration
        {
            SteamLoginOptions = new SteamLoginOptions
            {
                ReadPastedAddress = async (reason, ct) =>
                {
                    Emit("manual_login_required", new
                    {
                        reason,
                        instructions = SteamLoginService.PasteInstructions,
                    });
                    try
                    {
                        return await InputLines.Reader.ReadAsync(ct);
                    }
                    catch (ChannelClosedException)
                    {
                        return string.Empty;
                    }
                },
            },
        };

        var credentials = await registration.AcquireCredentialsAsync(cancellationToken);

        Status("steam", "Шаг 2/3: открываю окно Steam. Войди в нужный аккаунт и подтверди Steam Guard, если потребуется.");
        var steamLogin = await registration.RegisterWithRustPlusAsync(
            credentials,
            onLoginUrl: url => Emit("login_url", new { url }),
            cancellationToken: cancellationToken);

        SaveRegistration(stateDir, credentials, steamLogin.SteamId, steamLogin.Token);
        Status("registered", "Устройство Rust+ зарегистрировано. Сохранил FCM-данные с защитой Windows DPAPI.");

        await EmitPairingAsync(credentials, steamLogin.SteamId.ToString(), steamLogin.Token, cancellationToken);
        return 0;
    }

    private static async Task PumpInputAsync(CancellationTokenSource cancellation)
    {
        try
        {
            while (true)
            {
                var line = await Console.In.ReadLineAsync();
                if (line is null)
                    break;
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
