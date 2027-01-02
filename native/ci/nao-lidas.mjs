// CI: quantas não lidas o banco fictício guarda para uma conversa de `banco.mjs`. Só lê.
// Uso: node native/ci/nao-lidas.mjs <pasta de dados> <número da conversa>
import { DatabaseSync } from "node:sqlite";

const [dir, c] = process.argv.slice(2);
const db = new DatabaseSync(`${dir}/inbox.db`, { readOnly: true });
console.log(db.prepare("select unread from chats where jid = ?").get(`55110000${c.padStart(5, "0")}@s.whatsapp.net`).unread);
db.close();
