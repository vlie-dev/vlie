class Host {
    companion object First
    companion object Second //~ K14001 later-error
}

fun after() {
    missing() //~ K06004
}
