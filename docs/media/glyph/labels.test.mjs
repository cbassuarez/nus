import { test } from "node:test"
import assert from "node:assert/strict"
import { count, clip } from "./labels.mjs"

test("keep the accent with its letter", () => {
  assert.equal(clip("e\u0301clair", 1), "e\u0301")
})

test("keep both halves of a flag", () => {
  assert.equal(clip("🇯🇵 Tokyo", 1), "🇯🇵")
})

test("leave the skin tone intact", () => {
  assert.equal(clip("👋🏽 hello", 1), "👋🏽")
})

test("count the astronaut once", () => {
  assert.equal(count("👩‍🚀"), 1)
  assert.equal(clip("👩‍🚀 Ada", 1), "👩‍🚀")
})

test("respect a zero limit", () => {
  assert.equal(clip("abc", 0), "")
})
