class C {
    inline fun loop() {
        loop()
     // ^^^^^^ K11001
    }
}
