import { Icon, Status } from '../../../../../ui/src';
import type { AppView } from '../../shared/view';
import { say } from '../../shared/words/say';

/** Which Ollama writes the captions, with its model. A press opens the settings of captions. */
export function CaptionUse({ engine: { captions, captionSetup }, onOpen }: { engine: AppView['engine']; onOpen: () => void }) {
  const use = captions?.use;
  if (!use && !captionSetup) return null;
  return (
    <button type="button" className="caption-use" title={say('Open the caption settings')} onClick={onOpen}>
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
          <b>{say('Captions are not written yet')}</b>
          <Status tone="off">{say('Press to start')}</Status>
        </span>
      )}
    </button>
  );
}
