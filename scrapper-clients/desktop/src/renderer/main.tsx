import { createRoot } from 'react-dom/client';
import '../../../../scrapper-ui/styles/font.css';
import '../../../../scrapper-ui/styles/index.css';
import './app.css';
import { App } from './App';

createRoot(document.getElementById('root')!).render(<App />);
