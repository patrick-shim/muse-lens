// Looks into an installed app from outside. A package takes no debugger, only this.
const port = 9334;
export const debugging = `--remote-debugging-port=${port}`;
// The names of Instagram lead nowhere here, whatever an app does.
export const nowhere = '--host-resolver-rules=MAP *.instagram.com 127.0.0.1:9, MAP instagram.com 127.0.0.1:9, MAP *.cdninstagram.com 127.0.0.1:9, MAP *.fbcdn.net 127.0.0.1:9';
export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

export async function until(what, probe, seconds = 60) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(500)) {
    const found = await probe().catch(() => undefined);
    if (found) return found;
  }
  throw new Error(`Not reached: ${what}`);
}
export async function connect(url) {
  const socket = new WebSocket(url);
  const pending = new Map();
  let next = 0;
  socket.addEventListener('message', ({ data: text }) => {
    const message = JSON.parse(text);
    pending.get(message.id)?.(message);
    pending.delete(message.id);
  });
  await new Promise((done, failed) => {
    socket.addEventListener('open', done);
    socket.addEventListener('error', failed);
  });
  return {
    close: () => socket.close(),
    ask(method, params = {}) {
      const id = ++next;
      return Promise.race([
        new Promise((done) => {
          pending.set(id, done);
          socket.send(JSON.stringify({ id, method, params }));
        }),
        sleep(10_000).then(() => { throw new Error(`No answer to ${method}`); }),
      ]).then((reply) => {
        if (reply.error) throw new Error(`${method}: ${reply.error.message}`);
        return reply.result;
      });
    },
  };
}
export const json = async (path) => (await fetch(`http://127.0.0.1:${port}/json/${path}`)).json();
