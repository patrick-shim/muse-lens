import { createRoot } from 'react-dom/client';
import '../../../../ui/styles/font.css';
import '../../../../ui/styles/index.css';
import './styles/index.css';
import { App } from './App';

createRoot(document.getElementById('root')!).render(<App />);
