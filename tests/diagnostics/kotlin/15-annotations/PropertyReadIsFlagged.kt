@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Unstable

class Api {
    @Unstable
    val unstableProperty: Int = 1

    fun caller(): Int = unstableProperty
                     // ^^^^^^^^^^^^^^^^ K15001 bare-property
}
