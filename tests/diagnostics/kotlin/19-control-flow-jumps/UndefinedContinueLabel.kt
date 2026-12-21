fun g() {
    while (true) { continue@nope }
                        // ^^^^^ K19004
}
