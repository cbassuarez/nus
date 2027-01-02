return {
  tabs = {
    { edit = "labels.mjs", name = "Labels" },
    { page = "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Intl/Segmenter", name = "MDN" },
    { cwd = ".", name = "Tests", run = "node --test --watch" },
    { cwd = ".", name = "Examples", run = "node counts.mjs" },
  },
  tiles = {
    row = {
      { column = { 1, 3 } },
      { column = { 2, 4 } },
    },
  },
}
