//! tests: K14009 nested-declarations
//! expect: none
annotation class Tag {
    enum class Level { LOW }

    class Holder

    object Defaults

    annotation class Inner

    companion object {
        const val SIZE = 1
    }
}
