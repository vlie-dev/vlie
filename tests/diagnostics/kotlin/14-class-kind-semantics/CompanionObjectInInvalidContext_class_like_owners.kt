//! tests: K14002 class-like-owners
//! expect: none
class Plain {
    companion object
}

interface Contract {
    companion object
}

enum class Mode {
    ON;

    companion object
}

annotation class Tag {
    companion object
}
