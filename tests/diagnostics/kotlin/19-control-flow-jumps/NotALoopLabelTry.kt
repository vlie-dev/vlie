fun a() {
    guard@ try {
        while (true) break@guard
                       // ^^^^^^ K19005
    } finally {
    }
}
