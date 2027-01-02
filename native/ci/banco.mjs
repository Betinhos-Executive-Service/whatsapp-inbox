// CI: enche o inbox.db (já criado pelo app publicado) com conversas inventadas, no tamanho de um banco de uso real.
// Uso: node native/ci/banco.mjs <pasta de dados> [mensagens] [conversas]
import { DatabaseSync } from "node:sqlite";
import { copyFileSync, mkdirSync } from "node:fs";

const [dir, messages = "93000", chats = "600"] = process.argv.slice(2);
const db = new DatabaseSync(`${dir}/inbox.db`);
const words = "serviço motorista cliente reserva amanhã aeroporto horário confirmado veículo retorno endereço passageiro obrigação combinado chegada saída às não já você".split(" ");
const emoji = ["", "", "", " 👍", " 🚗", " 🙏🏽", " ✈️", " 👨‍👩‍👧", " 🇧🇷"];
const text = (i) => Array.from({ length: 4 + (i % 14) }, (_, k) => words[(i * 7 + k * 5) % words.length]).join(" ") + emoji[i % emoji.length];
const group = (c) => c % 9 === 4;
const jid = (c) => (group(c) ? `1203630000${String(c).padStart(5, "0")}@g.us` : `55110000${String(c).padStart(5, "0")}@s.whatsapp.net`);
const first = ["Conceição", "João", "Ângela", "Íris", "Antônio", "Lúcia", "Zoë", "Müller"];
const name = (c) => {
  if (c === 2) return "Assunção e Conceição Transportes Executivos, Eventos e Receptivo Internacional de Passageiros Ltda. 🚐";
  if (c === 3) return "🎉🎂";
  return `${group(c) ? "Grupo" : first[c % first.length]} Fictício ${c}${c % 11 === 0 ? " 🚗" : ""}`;
};
const status = (c) => ({ 5: "aguardando", 6: "resolvida" })[c % 7] ?? "aberta";
const now = Date.now();
const last = (c) => now - c * 60000;
db.exec("pragma synchronous = off"); // banco descartável: dispensa esperar o disco
db.exec("begin");
const chat = db.prepare("insert into chats (jid, saved_name, last_at, last_text, last_from_me, unread, pinned_at, status) values (?, ?, ?, ?, ?, ?, ?, ?)");
const photo = db.prepare("insert into photos (jid, file, fetched_at) values (?, ?, ?)");
mkdirSync(`${dir}/photos`, { recursive: true });
for (let c = 0; c < +chats; c++) {
  chat.run(jid(c), name(c), last(c), text(c), c % 3 === 0 ? 1 : 0, c % 5 === 1 ? c % 130 : 0, c === 0 ? now : null, status(c));
  if (c % 2 === 1) continue; // metade das contas fica sem foto
  const file = `${jid(c).replace(/[^a-zA-Z0-9]/g, "_")}.jpg`;
  copyFileSync(`${process.env.RUNNER_TEMP}/fotos/${c % 12}.jpg`, `${dir}/photos/${file}`);
  photo.run(jid(c), file, now);
}
const message = db.prepare("insert into messages (chat_jid, id, raw_jid, from_me, at, text, kind, participant, ack) values (?, ?, ?, ?, ?, ?, 'text', ?, ?)");
for (let i = 0; i < +messages; i++) {
  const c = i % +chats;
  const turn = Math.floor(i / +chats);
  const mine = (turn + c) % 3 === 0 ? 1 : 0;
  // Nas últimas minhas aparece cada estado de entrega; as antigas já foram lidas.
  const ack = mine ? (turn < 12 ? 1 + Math.floor(turn / 3) : 4) : null;
  message.run(jid(c), `FICTICIA${i}`, jid(c), mine, last(c) - turn * 1500000, text(turn * 13 + c), group(c) && !mine ? `55110000${String(turn % 7).padStart(5, "0")}@s.whatsapp.net` : null, ack);
}
db.exec("commit");
console.log(db.prepare("select (select count(*) from messages) as mensagens, (select count(*) from chats) as conversas, (select count(*) from photos where file is not null) as fotos").get());
db.close();
