interface Bar {
    companion object
}

fun make() {
    Bar() //~ K14035 companion-without-invoke
}
