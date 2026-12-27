const { contextBridge, ipcRenderer } = require('electron') as typeof import('electron');

const listen = (channel: string, listener: (value: never) => void) => {
  const receive = (_event: unknown, value: unknown) => listener(value as never);
  ipcRenderer.on(channel, receive);
  return () => {
    ipcRenderer.removeListener(channel, receive);
  };
};

contextBridge.exposeInMainWorld(
  'scrapper',
  Object.freeze({
    platform: process.platform === 'darwin' ? 'mac' : process.platform === 'win32' ? 'windows' : 'linux',
    viewport: (value: unknown) => ipcRenderer.invoke('scrapper:viewport', value),
    view: () => ipcRenderer.invoke('scrapper:view'),
    command: (command: unknown) => ipcRenderer.invoke('scrapper:command', command),
    profiles: (request: unknown) => ipcRenderer.invoke('scrapper:profiles', request),
    subscribe: (listener: (view: never) => void) => listen('scrapper:changed', listener),
    onScreen: (listener: (screen: never) => void) => listen('scrapper:screen', listener),
  }),
);
