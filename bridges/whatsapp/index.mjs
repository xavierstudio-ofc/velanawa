// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214
//
// Lightweight WhatsApp sidecar using @whiskeysockets/baileys.
// Communicates strictly with Velanawa Core over authenticated loopback TCP IPC.

import net from "node:net";
import path from "node:path";
import pino from "pino";
import makeWASocket, {
  DisconnectReason,
  useMultiFileAuthState,
  fetchLatestBaileysVersion,
} from "@whiskeysockets/baileys";
import qrcode from "qrcode-terminal";

const IPC_HOST = process.env.WHATSAPP_BRIDGE_HOST || "127.0.0.1";
const IPC_PORT = Number.parseInt(process.env.WHATSAPP_BRIDGE_PORT || "19731", 10);
const IPC_SECRET = (process.env.WHATSAPP_BRIDGE_SECRET || "").trim();
const ALLOWED_USERS = (process.env.WHATSAPP_ALLOWED_USERS || "")
  .split(",")
  .map((s) => s.trim())
  .filter(Boolean);

if (IPC_HOST !== "127.0.0.1" && IPC_HOST !== "localhost") {
  console.error("Error: WHATSAPP_BRIDGE_HOST must be loopback (127.0.0.1 or localhost).");
  process.exit(1);
}
if (IPC_SECRET.length < 12) {
  console.error("Error: WHATSAPP_BRIDGE_SECRET must be set (>= 12 chars).");
  process.exit(1);
}
if (ALLOWED_USERS.length === 0) {
  console.error("Error: WHATSAPP_ALLOWED_USERS whitelist is required.");
  process.exit(1);
}

const logger = pino({ level: process.env.LOG_LEVEL || "warn" });
const authDir = path.resolve(process.cwd(), "auth_info");

function isAllowed(jid) {
  const digits = String(jid || "").split("@")[0];
  return ALLOWED_USERS.some((id) => id === "*" || id === jid || id === digits);
}

function sendToCore(payload) {
  return new Promise((resolve, reject) => {
    const socket = net.createConnection({ host: IPC_HOST, port: IPC_PORT });
    let buffer = "";
    const timer = setTimeout(() => {
      socket.destroy();
      reject(new Error("IPC timeout"));
    }, 30_000);

    socket.on("connect", () => {
      socket.write(`${JSON.stringify({ ...payload, token: IPC_SECRET })}\n`);
    });
    socket.on("data", (chunk) => {
      buffer += chunk.toString("utf8");
      const newline = buffer.indexOf("\n");
      if (newline !== -1) {
        clearTimeout(timer);
        const line = buffer.slice(0, newline);
        socket.end();
        try {
          resolve(JSON.parse(line));
        } catch (err) {
          reject(err);
        }
      }
    });
    socket.on("error", (err) => {
      clearTimeout(timer);
      reject(err);
    });
  });
}

async function startWhatsApp() {
  const { state, saveCreds } = await useMultiFileAuthState(authDir);
  const { version } = await fetchLatestBaileysVersion();

  const sock = makeWASocket({
    version,
    logger,
    auth: state,
    printQRInTerminal: false,
  });

  sock.ev.on("creds.update", saveCreds);

  sock.ev.on("connection.update", (update) => {
    const { connection, lastDisconnect, qr } = update;
    if (qr) {
      console.log("Scan QR code with WhatsApp:");
      qrcode.generate(qr, { small: true });
    }
    if (connection === "open") {
      console.log(`WhatsApp bridge connected (IPC ${IPC_HOST}:${IPC_PORT}).`);
    }
    if (connection === "close") {
      const code = lastDisconnect?.error?.output?.statusCode;
      const shouldReconnect = code !== DisconnectReason.loggedOut;
      console.warn(`WhatsApp disconnected (code=${code}), reconnect=${shouldReconnect}`);
      if (shouldReconnect) {
        setTimeout(() => void startWhatsApp(), 3_000);
      }
    }
  });

  sock.ev.on("messages.upsert", async ({ messages, type }) => {
    if (type !== "notify") return;
    for (const msg of messages) {
      if (!msg.message || msg.key.fromMe) continue;
      const jid = msg.key.remoteJid;
      if (!jid || !isAllowed(jid)) continue;

      const text =
        msg.message.conversation ||
        msg.message.extendedTextMessage?.text ||
        "";
      if (!text.trim()) continue;

      try {
        const reply = await sendToCore({
          userId: jid,
          sessionId: `wa-${jid.split("@")[0]}`,
          text,
        });
        if (!reply.ok) {
          await sock.sendMessage(jid, { text: `Error: ${reply.error || "Core error"}` });
          continue;
        }
        for (const chunk of reply.chunks || []) {
          await sock.sendMessage(jid, { text: chunk });
        }
      } catch (err) {
        await sock.sendMessage(jid, {
          text: `Bridge tidak dapat menghubungi Velanawa Core: ${err.message}`,
        });
      }
    }
  });
}

startWhatsApp().catch((err) => {
  console.error("Fatal WhatsApp sidecar error:", err);
  process.exit(1);
});
