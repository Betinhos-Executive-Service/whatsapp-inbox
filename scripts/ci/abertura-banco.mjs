// CI: enche o inbox.db (já criado pelo app) com conversas e mensagens inventadas, no tamanho de um banco de uso real.
// Uso: node scripts/ci/abertura-banco.mjs <inbox.db> [mensagens] [conversas]
import { DatabaseSync } from "node:sqlite";

const [file, messages = "93000", chats = "600"] = process.argv.slice(2);
const db = new DatabaseSync(file);
const words = "serviço motorista cliente reserva amanhã aeroporto horário confirmado veículo retorno endereço passageiro obrigado combinado chegada saída".split(" ");
const text = (i) => Array.from({ length: 4 + (i % 14) }, (_, k) => words[(i * 7 + k * 5) % words.length]).join(" ");
const jid = (c) => `55110000${String(c).padStart(5, "0")}@s.whatsapp.net`;
const now = Date.now();
db.exec("pragma synchronous = off"); // banco descartável: dispensa esperar o disco
db.exec("begin");
const chat = db.prepare("insert into chats (jid, saved_name, last_at, last_text) values (?, ?, ?, ?)");
for (let c = 0; c < +chats; c++) chat.run(jid(c), `Contato fictício ${c}`, now - c * 60000, text(c));
const message = db.prepare("insert into messages (chat_jid, id, raw_jid, from_me, at, text, kind) values (?, ?, ?, ?, ?, ?, 'text')");
for (let i = 0; i < +messages; i++) message.run(jid(i % +chats), `FICTICIA${i}`, jid(i % +chats), i % 3 === 0 ? 1 : 0, now - i * 1000, text(i));
db.exec("commit");
console.log(db.prepare("select (select count(*) from messages) as mensagens, (select count(*) from messages_fts) as indexadas, (select count(*) from chats) as conversas").get());
db.close();
