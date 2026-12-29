import { Icon, Status } from '../../../../../ui/src';
import type { AppView } from '../../shared/view';

/** Which Ollama writes the captions, with its model. A press opens the settings of captions. */
export function CaptionUse({ engine: { captions, captionSetup }, onOpen }: { engine: AppView['engine']; onOpen: () => void }) {
  const use = captions?.use;
  if (!use && !captionSetup) return null;
  return (
    <button type="button" className="caption-use" title="캡션 설정 열기" onClick={onOpen}>
      <Icon name="sparkles" />
      {use ? (
        <span>
          <b>
            <i>Ollama</i> {use.computer} <i>{use.model}</i>
          </b>
          <Status tone={use.tone}>{use.text}</Status>
          {use.why && <small>{use.why}</small>}
        </span>
      ) : (
        <span>
          <b>캡션을 아직 쓰지 않습니다</b>
          <Status tone="off">누르면 시작할 수 있습니다</Status>
        </span>
      )}
    </button>
  );
}
