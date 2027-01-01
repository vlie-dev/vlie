fun f(items: List<Item>) {
    items.filter { it.visible }?.sorted()
    items.filter { candidate -> candidate.visible }?.map { candidate -> candidate.withDefaultName() }?.distinct()?.sorted()
}
