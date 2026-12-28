fun load() = build {
    val path = 1
    get(path) { path }
    get(path, Widget())
}
