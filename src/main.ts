import { mount } from 'svelte'
import './lib/tokens.css'
import { followTheme } from './lib/theme'
// The brand's fonts, bundled: latin subset, the weights the UI uses (500 text, 600 status).
import '@fontsource/inter/latin-500.css'
import '@fontsource/inter/latin-600.css'
import '@fontsource/jetbrains-mono/latin-500.css'
// The other pairs in Settings › Look: all bundled, but a window only reads
// the files of the fonts it uses.
import '@fontsource/geist-sans/latin-500.css'
import '@fontsource/geist-sans/latin-600.css'
import '@fontsource/geist-mono/latin-500.css'
import '@fontsource/ibm-plex-sans/latin-500.css'
import '@fontsource/ibm-plex-sans/latin-600.css'
import '@fontsource/ibm-plex-mono/latin-500.css'

// One page, four windows: the bar, Details (?view=details), the snap point
// placeholder (?view=ghost) and setup (?view=setup). Loaded apart,
// so each window gets only its own global styles.
followTheme()

const name = new URLSearchParams(location.search).get('view')
const view =
  name === 'details'
    ? import('./Details.svelte')
    : name === 'ghost'
      ? import('./Ghost.svelte')
      : name === 'setup'
        ? import('./Setup.svelte')
        : import('./App.svelte')

export default view.then(({ default: View }) =>
  mount(View, { target: document.getElementById('app')! }),
)
