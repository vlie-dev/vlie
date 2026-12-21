// Regression: annotation arg parsing leaked KUnexpectedInAnnotationArgument into
// subsequent tokens, causing false K01031 on things like `private set`, `get()`, etc.

var test7
    @Suppress(
        "UNUSED_VARIABLE"
    )
    get() = 42

var test9 = 42; private set

var test10 = 42
    private set

var test11 = 42
    @Suppress(
        "UNUSED_VARIABLE"
    )
    set(value) { field = value }

@Suppress("X")
class C {
    @Suppress("Y")
    val x = 1
}
