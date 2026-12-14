import { expect, test } from "bun:test";
import Ajv from "ajv/dist/2020.js";
import fixture from "../../../protocol/fixtures/composite-ui-v1.json";
import ui from "../../../protocol/schema/ui-tree.schema.json";
import extended from "../../../protocol/schema/ui-tree-v3.schema.json";
import events from "../../../protocol/schema/events.schema.json";
import commands from "../../../protocol/schema/commands.schema.json";
import guarded from "../../../protocol/schema/guarded-dispatch-v1.schema.json";
import spatial from "../../../protocol/schema/spatial-host-r1.schema.json";

const ajv = new Ajv({ strict: false }).addSchema(guarded).addSchema(spatial);
test("a v2 reader never needs to accept v3 roles, state or actions", () => {
  const v2 = ajv.compile(ui), v3 = ajv.compile(extended);
  expect(v2(fixture.legacy)).toBe(true);
  expect(v3(fixture.extended)).toBe(true);
  expect(v2({ ...fixture.extended, schemaVersion: 2 })).toBe(false);
  expect(v3(fixture.legacy)).toBe(false);
  const node = fixture.extended.nodes[1];
  for (const invalid of [{ ...node, role: "button" }, { ...node, parentId: undefined },
    { ...node, state: { modal: false } }, { ...node, actions: ["expand", "expand"] }]) {
    expect(v3({ ...fixture.extended, nodes: [invalid] })).toBe(false);
  }
});
test("tree actions carry one target through acceptance and completion", () => {
  const command = ajv.compile(commands), event = ajv.compile(events);
  expect(command({ type: "get_ui_tree_v3" })).toBe(true);
  expect(fixture.event.requestId).toBe(fixture.accepted.requestId);
  expect(fixture.event.nodeId).toBe(fixture.request.nodeId);
  for (const type of ["expand", "collapse"]) {
    expect(command({ ...fixture.request, type })).toBe(true);
    expect(command({ ...fixture.request, type, value: "toggle" })).toBe(false);
    expect(command({ ...fixture.request, id: 1, type: "guarded_" + type, expectedSessionEpoch: 1,
      expectedProfile: 0, expectedRevision: 3 })).toBe(true);
    expect(event({ ...fixture.event, type })).toBe(true);
    expect(event({ ...fixture.event, type, requestId: undefined })).toBe(false);
  }
});
