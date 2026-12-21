class Container {
    class Item
}

fun make(c: Container) {
    c.Item()
 // ^^^^^^^^ K06006
}
