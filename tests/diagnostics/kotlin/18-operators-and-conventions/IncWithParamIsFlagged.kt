class C {
    operator fun inc(n: Int): C = this
                 // ^^^^^^^^ K18002
}
