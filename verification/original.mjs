// Run the actual TypeScript helpers without importing the Electron runtime.
import { readFileSync } from 'node:fs'
import { stripTypeScriptTypes } from 'node:module'

const source = readFileSync(new URL('../src/utils.ts', import.meta.url), 'utf8')
const js = stripTypeScriptTypes(source.replace(/^import .* from '\.\/types'/, ''))
const utils = await import(`data:text/javascript;base64,${Buffer.from(js).toString('base64')}`)
const calls = JSON.parse(readFileSync(0, 'utf8'))
console.log(JSON.stringify(calls.map(([fn, ...args]) => utils[fn](...args))))
