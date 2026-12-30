// The computers in the stand-in server, with one that asks to be connected.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const one = (number, name, more = {}) => ({
  id: `00000000-0000-4000-8000-${String(number).padStart(12, '0')}`,
  name, os_name: 'macos', app_version: '0.00.15', connected: true, since: ago(9_000), last_seen: ago(1), ...more,
});

export class ComputerDesk {
  facts = {
    address: 'http://muselens.invalid:8081',
    waiting: [],
    installers: [],
    computers: [
      one(1, '거실 Mac'),
      one(2, '작업 PC', { os_name: 'windows', last_seen: ago(3) }),
      one(3, '서재 노트북', { connected: false, last_seen: ago(20_000) }),
    ],
  };
  /** `known`: whether it was connected before under this name. */
  asks({ name = '거실 Mac', known = false, machine = false, number = 7 } = {}) {
    const computer = this.facts.computers.find((of) => of.name === name);
    this.facts.waiting.push({
      request: `11111111-0000-4000-8000-${String(number).padStart(12, '0')}`,
      digits: '043741', name, os_name: 'macos', app_version: '0.00.15', asked_at: ago(1), until: ago(-9),
      ...(known && { known: { id: computer.id, name: computer.name, last_seen: computer.last_seen, same_machine: machine } }),
    });
  }
  change(path, body) {
    const { facts } = this;
    const [, id, step] = path.match(/([0-9a-f-]{36})\/(\w+)$/);
    if (step === 'name') {
      if (facts.computers.some((of) => of.id !== id && of.name === body.name)) return { status: 409, body: { code: 'computer_name_taken', message: '', retryable: false } };
      facts.computers.find((of) => of.id === id).name = body.name;
    } else if (step === 'order') Object.assign(facts.computers.find((of) => of.id === id), { ordered: { order: body.order, state: 'waiting', at: ago(0) } });
    else if (step === 'disconnect') Object.assign(facts.computers.find((of) => of.id === id), { connected: false, ...(body.sets_to || body.sets_end ? { sets: 0 } : {}) });
    else {
      const asked = facts.waiting.find((of) => of.request === id);
      if (!asked) return { status: 409, body: { code: 'connection_request_ended', message: '', retryable: false } };
      facts.waiting = facts.waiting.filter((of) => of !== asked);
      if (step === 'accept') {
        const same = facts.computers.find((of) => of.id === body.same);
        if (same) same.connected = true;
        else facts.computers.push(one(9, asked.name));
      }
    }
    return { status: 200, body: facts };
  }
}
