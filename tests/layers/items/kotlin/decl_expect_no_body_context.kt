@OptIn(kotlin.ExperimentalMultiplatform::class)
@kotlin.experimental.ExpectRefinement
expect class ExpectClass {
    fun member(value: Int): String
}

expect object ExpectObject {
    fun value(): Int
}
