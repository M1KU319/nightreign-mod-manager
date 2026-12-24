// Bundle a standalone demo for opening directly from disk. No build dependencies.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';

const path = file => new URL(file, import.meta.url);
const read = file => fs.readFileSync(path(file), 'utf8');
const art = fs.readFileSync(path('assets/cover.png')).toString('base64');
const logo = fs.readFileSync(path('assets/nightferry.jpg')).toString('base64');
const typeface = fs.readFileSync(path('../fonts/cinzel/Cinzel-VF.ttf')).toString('base64');
const license = read('../fonts/cinzel/OFL.txt');
const css = read('preview.css').replace('../fonts/cinzel/Cinzel-VF.ttf', () => 'data:font/ttf;base64,'+typeface);
const script = ['icons.js','nf1.js','exchange.js','preview.js'].map(read).join('\n');
const html = read('index.html')
  .replaceAll('assets/nightferry.jpg', () => 'data:image/jpeg;base64,'+logo)
  .replace('src="assets/cover.png"', () => `src="data:image/png;base64,${art}"`)
  .replace('<link rel="stylesheet" href="preview.css">', () => `<style>\n/*\n${license}\n*/\n${css}\n</style>`)
  .replace(/<script src="icons.js"><\/script>[\s\S]*?<script src="preview.js"><\/script>/, () => `<script>\n${script}\n</script>`);

assert.equal(html.split('data:image/png;base64,').length, 2);
assert.equal(html.split('data:image/jpeg;base64,').length, 3);
assert.equal(html.split('data:font/ttf;base64,').length, 2);
assert.equal(html.split('</script>').length, 2);
assert(!/<script src|<link rel="stylesheet"|(?:href|src)="(?!data:|#)|\/Users\/|file:\/\/|\bfetch\(/.test(html));

const out = path('../../target/local-preview/');
fs.mkdirSync(out, { recursive: true });
const motion = html
  .replace('</style>', () => read('showcase.css') + '\n</style>')
  .replace('</script>', () => read('showcase.js') + '\n</script>');
for (const [name, content] of [['夜渡界面预览.html', html], ['夜渡动效演示.html', motion]]) {
  const dest = new URL(name, out);
  fs.writeFileSync(dest, content);
  console.log(fileURLToPath(dest), fs.statSync(dest).size);
}
