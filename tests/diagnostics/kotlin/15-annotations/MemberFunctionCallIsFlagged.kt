@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Unstable

class Api {
    @Unstable
    fun unstableMethod() {}

    fun caller() {
        unstableMethod()
     // ^^^^^^^^^^^^^^^^ K15001 implicit-member-call
    }
}
