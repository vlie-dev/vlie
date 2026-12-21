class C {
    operator fun compareTo(o: C): Boolean = true
                               // ^^^^^^^ K18003
}
