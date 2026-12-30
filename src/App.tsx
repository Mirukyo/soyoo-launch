import { LauncherApp } from './components/LauncherApp';
import { VoicePillOverlay } from './components/VoicePillOverlay';

export function App() {
  const isVoicePill = new URLSearchParams(window.location.search).get('mode') === 'voice-pill';
  return isVoicePill ? <VoicePillOverlay /> : <LauncherApp />;
}

export default App;
