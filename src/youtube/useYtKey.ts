// The user's own YouTube Data API key, shared live between Settings, the add
// window and Spotlight (same pattern as the Genius token).
import React from 'react';
import { onYtKeyChange, readYtKey, writeYtKey } from './ytApi';

export function useYtKey(): [string, (v: string) => void] {
  const [key, setKey] = React.useState<string>(readYtKey);
  React.useEffect(() => onYtKeyChange(() => setKey(readYtKey())), []);
  return [key, writeYtKey];
}
