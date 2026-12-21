fun c() {
    sel@ when (1) { else -> while (true) break@sel }
                                           // ^^^^ K19005
}
