fun b() {
    tag@ if (true) { while (true) continue@tag }
                                       // ^^^^ K19005
}
