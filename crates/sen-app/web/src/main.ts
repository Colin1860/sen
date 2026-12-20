import './theme.css';
import './ui.css';
import { mount } from 'svelte';
import App from './App.svelte';
import { loadFonts } from './fonts';

// Monaco measures character widths once, so the code font must be ready before it starts.
loadFonts().finally(() => mount(App, { target: document.getElementById('app')! }));
