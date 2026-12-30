// What the app asks the server besides its profiles. The engine lets nothing else through, and
// its test `every_route_of_the_app_can_be_asked` reads this list: one that the engine does not
// know fails there, and one that is not here does not compile.
import type { ProfileAnswer } from '../../shared/view';

export const SERVER = '/api/v1';
export const ROUTES = [
  'GET /health',
  'GET /computers',
  'PUT /computers/own/name',
  'POST /computers/own/disconnect',
  'GET /captions',
  'GET /photo-choice',
  'PUT /photo-choice',
  'GET /speed',
  'PUT /speed',
  'GET /settings',
  'PUT /settings',
  'GET /chosen',
  'PUT /chosen',
  'POST /chosen/passed',
  'POST /chosen/left',
  'PUT /chosen/now',
  'POST /logs',
] as const;

/** Which version answers. It lies beside the routes, as any app may ask any server for it. */
export const VERSION = { method: 'GET', path: '/healthz' } as const;

/** Where the screens of the server open, and with which key. No route: the engine finds it out. */
export const SCREENS = { method: 'GET', path: 'screens' } as const;

type Request<Route> = Route extends `GET ${infer Path}`
  ? { method: 'GET'; path: Path; body?: never }
  : Route extends `PUT ${infer Path}`
    ? { method: 'PUT'; path: Path; body: Record<string, unknown> }
    : Route extends `POST ${infer Path}`
      ? { method: 'POST'; path: Path; body: Record<string, unknown> }
      : never;
export type ServerRequest = Request<(typeof ROUTES)[number]>;
export type AskServer = (request: ServerRequest) => Promise<ProfileAnswer>;
