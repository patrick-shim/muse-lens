// This computer has no network at all, so nothing is known about the server. The owner is told what is
// wrong here, and is not sent to look after a server that may well be running.
import { SITUATIONS } from '../../../../../server/generated/situations';
import type { AppView } from '../../shared/view';

const HERE = 'network';

/** The same view with the right one to blame. */
export function withoutNetwork(view: AppView): AppView {
  if (view.run.situation === 'server_away' || view.run.situation === 'server_lost') view.run.situation = HERE;
  if (view.engine?.trouble === 'server_lost') view.engine.trouble = HERE;
  if (view.health?.trouble === 'server_away') {
    const { tone, title } = SITUATIONS[HERE];
    const parts = view.health.parts.map((part) => (part.part === 'server' ? { ...part, tone, text: title } : part));
    view.health = { ...view.health, trouble: HERE, parts };
  }
  return view;
}
