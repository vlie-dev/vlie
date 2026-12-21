fun testExtensionPropertyInWhenSubject() {
    when (val Int.a: String = "") {
        "" -> a
    }
}
