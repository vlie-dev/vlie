//! expect: none
interface Compiler {
    companion object {
        sealed interface Result
    }
    class Ok : Result
}

interface HeaderTarget
class HeaderOwner {
    companion object : HeaderTarget {
        class HeaderTarget
    }
}
