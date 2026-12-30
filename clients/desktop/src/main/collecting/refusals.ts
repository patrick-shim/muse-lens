// Why the host did not take a request, as the owner reads it: what is in the way, and what to do.
// Nobody is sent to wait or to look where that would change nothing.
import type { CommandReply } from '../../host/base/contracts';
import type { HostState } from '../../host/base/types';
import { requestProblem } from '../../../../../ui/src/words/words';
import type { CommandAnswer, ProfileAnswer } from '../../shared/view';
import { problemWords } from './engine-view';

export type Refusal = readonly [words: string, code?: CommandAnswer['code']];

/** Why nothing can be chosen while the server does not answer. */
const UNREAD = '서버의 답을 읽지 못했습니다. 잠시 뒤 다시 골라 주세요.';
const AWAY = '서버와 잠깐 끊겼습니다. 연결되면 다시 골라 주세요.';
export const cutOff = ({ connection }: HostState) => (connection.situation === 'server_unread' ? UNREAD : AWAY);
/** Words that are no longer true once the server answers. */
export const isCutOff = (said: string | undefined) => said === UNREAD || said === AWAY;

export const UNCONNECTED: Refusal = ['앱이 아직 서버에 연결되지 않았습니다. 설정에서 연결한 뒤 다시 해 주세요.', 'not_connected'];
/** Why no screen of the server opens. */
export function noScreen({ status, body }: ProfileAnswer): Refusal {
  const code = String((body as { code?: unknown } | null | undefined)?.code);
  if (code === 'app_not_connected') return UNCONNECTED;
  if (status !== 401 && !['engine_silent', 'database_unavailable'].includes(code)) return [problemWords('server_lost')];
  const { title, youCan } = requestProblem(status === 401 ? 'app_refused' : code);
  return [`${title}. ${youCan}`];
}
const OURS = '앱이 이 일을 해내지 못했습니다. 앱에서 생긴 문제이고, 받은 사진은 그대로 있습니다. 한 번 더 해 보고, 되풀이되면 상태 화면에서 점검 보고서를 만들어 주세요.';

export function whyNot(state: HostState, code: CommandReply['code']): Refusal {
  const { connection, recovery, mode, profiles, selectedProfile } = state;
  switch (code) {
    case 'busy':
      return ['앞의 일을 마무리하고 있습니다. 몇 초 뒤 다시 해 주세요.'];
    case 'browser_quarantined':
      return ['인스타그램 화면이 멈춰서 더 쓸 수 없습니다. 앱을 다시 열어 주세요. 받은 사진은 그대로 있습니다.'];
    case 'account_switch_failed':
      return ['지금 계정에서 로그아웃하지 못했습니다. 한 번 더 해 주세요.'];
  }
  if (!connection.bootstrapSelected) return UNCONNECTED;
  switch (code) {
    case 'configuration':
      if (connection.phase === 'error') return ['서버에 닿지 않습니다. 연결되면 다시 해 주세요.'];
      if (connection.phase !== 'ready') return ['서버에 연결하는 중입니다. 몇 초 뒤 다시 해 주세요.'];
      if (recovery.current?.disposition === 'cancelled') return ['하던 일은 서버에서 취소됐습니다. 프로필을 다시 골라 새로 받아 주세요.'];
      if (recovery.current) return ['서버가 하던 일을 아직 마무리하지 못했습니다. 잠시 뒤 다시 하거나, 다른 프로필을 먼저 골라 받아 주세요.'];
      if (mode === 'one' && !profiles.some(({ username }) => username === selectedProfile)) return ['고른 프로필이 지금은 받을 수 있는 목록에 없습니다. 프로필을 다시 골라 주세요.'];
      return [OURS];
    default:
      return [OURS];
  }
}
