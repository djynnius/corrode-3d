// Checks of the JavaScript library that need no graphics device.
// Run after scripts/build-js.sh: node crates/corrode-3d/web/test.mjs

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import init, { Camera, Film, Scene } from "../../../dist/js/corrode_3d.js";

const at = (path) => new URL(path, import.meta.url);
await init({ module_or_path: await readFile(at("../../../dist/js/corrode_3d_bg.wasm")) });

const near = (found, wanted) =>
  found.forEach((value, i) => assert.ok(Math.abs(value - wanted[i]) < 1e-5, `${found} is not ${wanted}`));

const scene = new Scene();
assert.equal(scene.bounds(), undefined);
const red = scene.addMaterial({ color: [0.8, 0.05, 0.05], roughness: 0.3 });
const box = scene.addBox(1, 2, 3, red);
scene.setPosition(box, 10, 0, 0);
near(scene.bounds()[0], [9.5, -1, -1.5]);
near(scene.bounds()[1], [10.5, 1, 1.5]);
const triangle = scene.addMesh(new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]), new Uint32Array([0, 1, 2]));
scene.setParent(triangle, box);
scene.setName(triangle, "flag");
assert.equal(scene.find("flag"), triangle);
assert.equal(scene.find("no such thing"), undefined);
scene.setSurroundings([0.1, 0.1, 0.2], [0, 0, 0], [0, 0, 0]);

// What is wrong is said, and thrown as an Error.
assert.throws(() => scene.addMaterial({ colour: [1, 0, 0] }), /"colour" is not one of color/);
assert.throws(() => scene.addMaterial({ color: [1, 0] }), /three numbers/);
assert.throws(() => scene.setPosition(99, 0, 0, 0), /nothing numbered 99/);
assert.throws(() => scene.setParent(box, triangle), /under itself/);
assert.throws(() => Scene.read(new Uint8Array([1, 2, 3])), Error);

const room = Scene.read(await readFile(at("../../corrode-core/tests/usd/set.usdz")));
assert.deepEqual(room.cameras(), ["Cam"]);
near(room.camera(0).position, [3.5, 2.4, 3.8]);
assert.match(room.warnings[0], /animation/);

const camera = new Camera(0, 1, 5, 0, 1, 0);
camera.setLens(50);
camera.setFocus(2);
near(camera.target, [0, 1, 0]);

const film = Film.parse(await readFile(at("../../corrode-film/src/example.json"), "utf8"));
assert.equal(film.shots()[0].id, "1A");
assert.deepEqual(film.files(), []);
assert.throws(() => Film.parse("{}"), /not sound/);

console.log("the JavaScript library passes");
