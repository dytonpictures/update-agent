import { dienst } from "./dienst.mjs";

Deno.serve(dienst((name: string) => Deno.env.get(name), fetch));
