// One labelling worker: an instance of the WebAssembly with the tag-role
// model loaded. It is given cards and answers with what the model points
// out, one request at a time. Whatever goes wrong is answered as a
// problem, and the page then ends this worker (labels.js).

import init, { Labeller } from './rung_web.js';

let labeller = null;

async function load({ module, weights, settings }) {
  await init({ module_or_path: module });
  labeller = new Labeller(new Uint8Array(weights), settings);
  return { model: labeller.name(), note: labeller.note() ?? null };
}

self.onmessage = async ({ data: { load: toLoad, cards } }) => {
  try {
    const value = toLoad ? await load(toLoad) : JSON.parse(labeller.answers(JSON.stringify(cards)));
    self.postMessage({ value });
  } catch (problem) {
    self.postMessage({ problem: String((problem && problem.message) || problem) });
  }
};
