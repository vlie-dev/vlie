//! expect: none
fun interface Compiler {
    operator fun invoke(): Result
    companion object {
        sealed interface Result {
            data object Ok : Result
            data class Failed(val error: String) : Result
        }
    }
}
