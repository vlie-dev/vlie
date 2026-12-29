//! tests: K15001 level-of-another-enum
//! varies: `level` names an entry of an enum other than `RequiresOptIn.Level`
enum class Other { WARNING, ERROR }

@RequiresOptIn(level = Other.ERROR)
annotation class Marker

@RequiresOptIn(level = Other.WARNING)
annotation class Lenient

@Marker
fun api() {}

@Lenient
fun lenient() {}

fun caller() {
    api()
    //~^ K15001 level-of-another-enum
    lenient()
}
