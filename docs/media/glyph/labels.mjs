const letters = new Intl.Segmenter("en", {
  granularity: "grapheme",
})

export function count(text) {
  return Array.from(letters.segment(text)).length
}

export function clip(text, limit) {
  let label = ""
  for (const part of letters.segment(text)) {
    if (limit-- <= 0) break
    label += part.segment
  }
  return label
}
