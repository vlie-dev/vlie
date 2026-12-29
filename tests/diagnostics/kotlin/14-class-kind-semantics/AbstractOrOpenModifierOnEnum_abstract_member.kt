//! tests: K14003 abstract-member
//! expect: none
enum class Mode {
    ON {
        override fun label(): String = "on"
    };

    abstract fun label(): String
}
