class E {
    constructor() : this(1)
                 // ^^^^^^^ K24002
    constructor(a: Int) : this(1, 2)
                       // ^^^^^^^^^^ K24002
    constructor(a: Int, b: Int) : this()
                               // ^^^^^^ K24002
}
