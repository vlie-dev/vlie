//! expect: none
//! tests: K14027 bare-secondary-constructor
enum class Status(val code: Int) {
    ACTIVE;
    constructor() : this(0)
}
