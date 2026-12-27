# 5. One root view holds the interface state

**Status:** accepted

**Decision.** `RelayApp` is the only GPUI view with state. Tabs are plain
structs that own their input entities. Menus, the palette, dialogs, toasts and
autocomplete are fields of `RelayApp`, drawn last, above everything.

**Why.** Almost every action crosses areas (saving a tab changes the tree, the
status bar and the problems list). One owner keeps those updates ordinary
method calls instead of events between views, and makes session save and
restore a matter of serializing one struct.

**Cost.** `app.rs` is large, and any change re-renders the window. GPUI's
rendering is fast enough that this has not been measurable; long lists
(tree, JSON tree) are virtualized with `uniform_list`.
