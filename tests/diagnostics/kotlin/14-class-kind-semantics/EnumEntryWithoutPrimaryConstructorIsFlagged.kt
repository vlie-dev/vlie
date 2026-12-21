enum class Mode {
    OK(1),
    TOO_MANY(1, 2),
 // ^^^^^^^^ K14027
    MISSING;
 // ^^^^^^^ K14027

    constructor(code: Int)
}

enum class ImplicitZeroArg {
    OK,
    BAD(1)
 // ^^^ K14027
}
