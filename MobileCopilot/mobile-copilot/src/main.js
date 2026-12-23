import { invoke } from "@tauri-apps/api/core";

const byId = (id) => document.getElementById(id);
let pollInProgress = false;

function switchTab(tab) {
  document.querySelectorAll(".tab").forEach((node) => node.classList.toggle("active", node.id === `tab-${tab}`));
  document.querySelectorAll("#bottom-nav button").forEach((node) => node.classList.toggle("active", node.dataset.tab === tab));
}

document.querySelectorAll("#bottom-nav button").forEach((button) => {
  button.addEventListener("click", () => switchTab(button.dataset.tab));
});

function addText(parent, tag, value, className = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.textContent = value == null ? "" : String(value);
  parent.appendChild(node);
  return node;
}

async function sendMessage() {
  const input = byId("chat-input");
  const text = input.value.trim();
  if (!text) return;
  try {
    await invoke("send_chat", { text });
    input.value = "";
  } catch (error) {
    alert(String(error));
  }
}
byId("send-button").addEventListener("click", sendMessage);
byId("chat-input").addEventListener("keydown", (event) => {
  if (event.key === "Enter") sendMessage();
});

async function addTrack() {
  const input = prompt("Введите SteamID64 (17 цифр) или ссылку BattleMetrics:");
  if (!input) return;
  try {
    const result = await invoke("track_player", { input: input.trim() });
    alert(String(result ?? "Игрок добавлен"));
    await refreshTracker();
  } catch (error) {
    alert(String(error));
  }
}
byId("add-track").addEventListener("click", addTrack);

async function removeTrack(id) {
  try {
    await invoke("untrack_player", { id: String(id) });
    await refreshTracker();
  } catch (error) {
    alert(String(error));
  }
}

async function connectServer() {
  const ip = byId("srv-ip").value.trim();
  const rawPort = byId("srv-port").value.trim();
  const steam = byId("srv-steam").value.trim();
  const token = byId("srv-token").value.trim();
  const serverId = byId("srv-serverid").value.trim();
  const name = byId("srv-name").value.trim();
  const demo = byId("srv-demo").checked;
  const port = rawPort ? Number(rawPort) : 0;

  if (!demo && (!serverId || steam.length !== 17 || !/^[0-9]+$/.test(steam) || !/^-?[0-9]+$/.test(token))) {
    alert("Для Rust+ нужны Server ID, SteamID64 из 17 цифр и числовой Player Token.");
    return;
  }
  if (rawPort && (!Number.isInteger(port) || port < 1 || port > 65535)) {
    alert("Порт должен быть числом от 1 до 65535.");
    return;
  }

  try {
    await invoke("connect_rustplus", {
      ip,
      port,
      steamId: steam || "0",
      playerToken: token || "0",
      serverId: serverId,
      name,
      demo,
    });
    await refreshServer();
  } catch (error) {
    alert("Ошибка подключения: " + String(error));
  }
}
byId("connect-server").addEventListener("click", connectServer);

async function disconnectServer() {
  try {
    await invoke("disconnect_server");
    await refreshServer();
  } catch (error) {
    alert(String(error));
  }
}
byId("disconnect-server").addEventListener("click", disconnectServer);

async function preloadServerForm() {
  try {
    const config = await invoke("get_config");
    const server = config?.servers?.[0];
    if (!server) return;
    byId("srv-name").value = server.name ?? "";
    byId("srv-ip").value = server.ip ?? "";
    byId("srv-port").value = server.port ?? "";
    byId("srv-steam").value = server.steam_id ?? "";
    byId("srv-token").value = server.player_token ?? "";
    byId("srv-serverid").value = server.server_id ?? "";
    byId("srv-demo").checked = Boolean(server.demo);
  } catch (error) {
    console.error("Не удалось загрузить конфигурацию:", error);
  }
}

async function refreshChat() {
  let chat;
  try {
    chat = await invoke("get_chat");
  } catch (error) {
    console.error("Не удалось обновить чат:", error);
    return;
  }
  if (!chat?.ok) return;
  const container = byId("chat-messages");
  const fragment = document.createDocumentFragment();
  for (const message of (Array.isArray(chat.messages) ? chat.messages : [])) {
    const line = document.createElement("div");
    line.className = "chat-line";
    addText(line, "strong", message?.name ?? "Игрок");
    addText(line, "p", message?.message ?? "");
    fragment.appendChild(line);
  }
  if (!fragment.childNodes.length) {
    addText(fragment, "div", "Сообщений пока нет", "empty-state");
  }
  container.replaceChildren(fragment);
  container.scrollTop = container.scrollHeight;
}

async function refreshTracker() {
  let tracker;
  try {
    tracker = await invoke("get_tracked");
  } catch (error) {
    console.error("Не удалось обновить трекер:", error);
    return;
  }
  if (!tracker?.ok) return;
  const container = byId("tracker-list");
  const players = Array.isArray(tracker.players) ? tracker.players : [];
  if (!players.length) {
    const empty = document.createElement("div");
    empty.className = "empty-state";
    empty.textContent = "Список пока пуст";
    container.replaceChildren(empty);
    return;
  }
  const fragment = document.createDocumentFragment();
  for (const player of players) {
    const card = document.createElement("div");
    card.className = "tracked-player";
    const top = document.createElement("div");
    top.className = "tracked-player__top";
    const online = String(player?.online ?? "unknown");
    const icon = online === "online" ? "🟢" : online === "offline" ? "⚫" : online === "error" ? "🔴" : "⚪";
    addText(top, "strong", `${icon} ${player?.nickname ?? "Неизвестный игрок"}`);
    const remove = document.createElement("button");
    remove.type = "button";
    remove.className = "remove-track";
    remove.textContent = "Удалить";
    remove.addEventListener("click", () => removeTrack(player?.steam_id));
    top.appendChild(remove);
    card.appendChild(top);
    addText(card, "div", player?.steam_id ?? "", "muted-small");
    if (player?.game) addText(card, "div", "🎮 " + player.game, "game-line");
    if (player?.error) addText(card, "div", player.error, "error-line");
    fragment.appendChild(card);
  }
  container.replaceChildren(fragment);
}

async function refreshServer() {
  let status;
  try {
    status = await invoke("get_server_status");
  } catch (error) {
    console.error("Не удалось обновить статус сервера:", error);
    return;
  }
  const container = byId("server-status");
  const online = Boolean(status?.connected);
  byId("header-status").textContent = online ? "CONNECTED" : "OFFLINE";
  byId("header-status").classList.toggle("online", online);
  const fragment = document.createDocumentFragment();
  addText(fragment, "strong", online ? "Подключено" : "Нет подключения", "connection-state");
  if (status?.name) addText(fragment, "div", status.name);
  addText(fragment, "div", `Игроки: ${status?.players ?? 0}/${status?.max_players ?? 0} · Очередь: ${status?.queue ?? 0}`);
  const time = status?.time;
  const timeText = Number.isFinite(time) ? `${Math.floor(time)}:${Math.floor((time % 1) * 60).toString().padStart(2, "0")}` : "—";
  addText(fragment, "div", "Время на сервере: " + timeText);
  if (status?.last_error) addText(fragment, "div", status.last_error, "error-line");
  container.replaceChildren(fragment);
}

async function poll() {
  if (pollInProgress || document.visibilityState === "hidden") return;
  pollInProgress = true;
  try {
    await Promise.allSettled([refreshChat(), refreshTracker(), refreshServer()]);
  } finally {
    pollInProgress = false;
  }
}

async function initialize() {
  await preloadServerForm();
  await poll();
  setInterval(poll, 3000);
}

initialize().catch((error) => console.error("MobileCopilot init failed:", error));
