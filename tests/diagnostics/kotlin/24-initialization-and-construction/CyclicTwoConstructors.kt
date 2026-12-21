class C {
    constructor() : this(1)
                 // ^^^^^^^ K24002
    constructor(n: Int) : this()
                       // ^^^^^^ K24002
}
