import { styleText } from "node:util"
import { count } from "./labels.mjs"

const examples = {
  letter: "e",
  accented: "e\u0301",
  flag: "🇯🇵",
  wave: "👋🏽",
  astronaut: "👩‍🚀",
  family: "👩‍👩‍👦‍👦",
}

console.log(styleText("bold", "\nSample        UTF-16  Points  Graphemes"))
for (const [name, text] of Object.entries(examples)) {
  const units = String(text.length).padStart(6)
  const points = String([...text].length).padStart(7)
  const clusters = String(count(text)).padStart(10)
  console.log(name.padEnd(13), styleText("yellow", units), points, styleText("cyan", clusters))
}
console.log()
