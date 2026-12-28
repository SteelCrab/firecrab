import { Film } from './scene.js'
import { foldFilm, seenFilm, state, words } from './app.js'

class SceneCard extends HTMLElement {
  connectedCallback() {
    const { scenes, labels } = words.films
    const key = 'scene.' + this.key
    this.stop = Film.card(this, [scenes[this.key]], labels, {
      open: !state.folded_films.includes(key) && (!state.seen_films.includes(key) || state.open_films.includes(key)),
      seen: seenFilm,
      fold: foldFilm,
    })
  }

  disconnectedCallback() {
    this.stop?.()
  }
}

customElements.define('scene-card', SceneCard)

export function scene(key) {
  if (!words.films.scenes[key]) return document.createDocumentFragment()
  const card = document.createElement('scene-card')
  card.key = key
  return card
}
