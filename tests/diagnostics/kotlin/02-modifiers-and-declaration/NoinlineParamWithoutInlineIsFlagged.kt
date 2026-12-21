fun runIt(noinline block: () -> Unit) {
       // ^^^^^^^^ K02029
    block()
}
