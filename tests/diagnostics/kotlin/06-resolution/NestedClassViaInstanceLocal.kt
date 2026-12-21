class Registry {
    class Key
}

fun lookup(r: Registry) {
    val k = r.Key
         // ^^^^^ K06006
}
