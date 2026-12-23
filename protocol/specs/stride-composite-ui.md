# Stride composite controls

The Windows desktop Stride adapter implements the existing
[composite UI contract](composite-ui.md). It advertises all four UI capabilities
before the bridge starts. No extra transport or schema is required.

| Stride source | Role | Semantics |
| --- | --- | --- |
| ModalElement | dialog | Name as label, IsModal as modal state, standard children collected automatically |
| Registered tree | tree, treeitem | Optional scroll, selection, idempotent expand and collapse on branches |
| Registered menu | menu, menuitem | Click, optional checked state, submenus under their opener |
| Registered dialog | dialog, text, button | Optional modal state, body and button callbacks |

A registered panel retains its own node and replaces its visual descendants with
one logical subtree. A closed provider returns no subtree. Keys are unique
within the panel. The same key with a different instance or registration
begins a new binding lifetime. V2 clients see inert panels for tree roles.
The last visible modal in collection order blocks all nodes outside its subtree.
Within a panel, Stride supplies the visual order. For separate UI components,
the game must arrange collection in back-to-front order.

After successful publication, the adapter skips rejected requests and invokes
at most one valid operation per frame. It publishes the resulting model on the
next frame. See [registration and lifetime examples](../../examples/dotnet-stride/README.md#composite-ui).
