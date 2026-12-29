sealed class S private constructor(val n: Int) {
    public constructor() : this(0)
 // ^^^^^^ K14013 public-secondary
}
