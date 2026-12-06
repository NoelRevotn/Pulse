import { mount } from 'svelte'
// The brand's fonts, bundled: latin subset, the weights the UI uses.
import '@fontsource/inter/latin-500.css'
import '@fontsource/jetbrains-mono/latin-500.css'
import App from './App.svelte'

const app = mount(App, {
  target: document.getElementById('app')!,
})

export default app
