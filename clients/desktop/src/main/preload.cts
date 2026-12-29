const { contextBridge, ipcRenderer } = require('electron') as typeof import('electron');

const listen = (channel: string, listener: (value: never) => void) => {
  const receive = (_event: unknown, value: unknown) => listener(value as never);
  ipcRenderer.on(channel, receive);
  return () => {
    ipcRenderer.removeListener(channel, receive);
  };
};

contextBridge.exposeInMainWorld(
  'muselens',
  Object.freeze({
    platform: process.platform === 'darwin' ? 'mac' : process.platform === 'win32' ? 'windows' : 'linux',
    viewport: (value: unknown) => ipcRenderer.invoke('muselens:viewport', value),
    view: () => ipcRenderer.invoke('muselens:view'),
    command: (command: unknown) => ipcRenderer.invoke('muselens:command', command),
    profiles: (request: unknown) => ipcRenderer.invoke('muselens:profiles', request),
    trial: () => ipcRenderer.invoke('muselens:trial'),
    dropped: () => ipcRenderer.invoke('muselens:dropped'),
    subscribe: (listener: (view: never) => void) => listen('muselens:changed', listener),
    onScreen: (listener: (screen: never) => void) => listen('muselens:screen', listener),
    onSeen: (listener: (seen: never) => void) => listen('muselens:seen', listener),
    onPage: (listener: (picture: never) => void) => listen('muselens:page', listener),
    onMachine: (listener: (reading: never) => void) => listen('muselens:machine', listener),
  }),
);
