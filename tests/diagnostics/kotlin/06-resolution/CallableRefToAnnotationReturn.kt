annotation class Inject

fun make(): () -> Any {
    return ::Inject
        // ^^^^^^^^ K06012
}
