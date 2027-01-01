/** The command line of the engine. A request that does not fit its mode never starts one. */
import { ClientFault, safeText, username, uuid } from '../base/protocol';
import { path } from './pipe';
import type { Mode, RunOptions } from './types';

const modes: Mode[] = [
  'check',
  'profiles',
  'run',
  'retry',
  'enroll',
  'save-run',
  'restore-run',
];

export function engineArguments(mode: Mode, bootstrap: string, input: RunOptions): string[] {
  if (!modes.includes(mode)) throw new ClientFault('configuration');
  path(bootstrap);
  const keys = [
    'profile',
    'campaignId',
    'expectedCampaignId',
    'expectedJobId',
    'sameProfile',
    'asked',
    'visit',
    'enrollmentCode',
    'agentName',
  ];
  if (
    Object.keys(input).some((key) => !keys.includes(key)) ||
    [input.profile, input.sameProfile].some((name) => name !== undefined && !username(name)) ||
    [input.campaignId, input.expectedCampaignId, input.expectedJobId].some(
      (value) => value !== undefined && !uuid(value),
    ) ||
    (input.agentName !== undefined &&
      !safeText(input.agentName, 256)) ||
    (input.enrollmentCode !== undefined &&
      (mode !== 'enroll' ||
        typeof input.enrollmentCode !== 'string' ||
        !safeText(input.enrollmentCode, 1024)))
  )
    throw new ClientFault('configuration');
  const movement = mode === 'save-run' || mode === 'restore-run';
  if (
    ((input.profile !== undefined || input.campaignId !== undefined) && mode !== 'run') ||
    // Nothing that goes on by itself may say it.
    (input.sameProfile !== undefined &&
      (mode !== 'run' || input.campaignId === undefined || input.expectedJobId !== undefined)) ||
    (input.asked !== undefined &&
      (input.asked !== true ||
        (mode !== 'retry' && (mode !== 'run' || input.expectedJobId !== undefined)))) ||
    // Only work on posts can be one visit of several.
    (input.visit !== undefined && (input.visit !== true || (mode !== 'run' && mode !== 'retry'))) ||
    (mode === 'retry' &&
      (input.expectedCampaignId === undefined || input.expectedJobId === undefined)) ||
    (movement && input.expectedCampaignId === undefined) ||
    (mode === 'run' &&
      (input.expectedCampaignId !== undefined ||
        (input.expectedJobId !== undefined && input.campaignId === undefined))) ||
    (!movement &&
      mode !== 'retry' &&
      mode !== 'run' &&
      (input.expectedCampaignId !== undefined || input.expectedJobId !== undefined))
  )
    throw new ClientFault('configuration');
  const args = [mode, '--bootstrap', bootstrap];
  for (const [key, option] of [
    ['profile', '--profile'],
    ['campaignId', '--campaign-id'],
    ['expectedCampaignId', '--expected-campaign-id'],
    ['expectedJobId', '--expected-job-id'],
    ['sameProfile', '--same-profile'],
  ] as const) {
    if (input[key] !== undefined) args.push(option, input[key]);
  }
  if (input.asked) args.push('--asked-by', 'owner');
  if (input.visit) args.push('--as', 'visit');
  return args;
}
