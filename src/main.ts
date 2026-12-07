import { mount } from 'svelte'
// The brand's fonts, bundled: latin subset, the weights the UI uses (500 text, 600 status).
import '@fontsource/inter/latin-500.css'
import '@fontsource/inter/latin-600.css'
import '@fontsource/jetbrains-mono/latin-500.css'

// One page, two windows: the bar, or Details (?view=details). Loaded apart,
// so each window gets only its own global styles.
const view =
  new URLSearchParams(location.search).get('view') === 'details'
    ? import('./Details.svelte')
    : import('./App.svelte')

export default view.then(({ default: View }) =>
  mount(View, { target: document.getElementById('app')! }),
)
