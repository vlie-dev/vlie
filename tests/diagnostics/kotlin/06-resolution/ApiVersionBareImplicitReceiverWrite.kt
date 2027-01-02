//! verdict: kotlinc 2.5.0 reject h=97b522d2e15b0072 UNRESOLVED_REFERENCE@12:9 UNRESOLVED_REFERENCE@18:5
//! language-version: 2.2
//! api-version: 2.2
class Holder {
    @get:SinceKotlin("2.3")
    var getterNew: Int = 1
    @set:SinceKotlin("2.3")
    var setterNew: Int = 2

    fun write() {
        getterNew = 3
        setterNew = 4 //~ K06004 api-version-bare-implicit-receiver-write
    }
}

fun Holder.writeExtension() {
    getterNew = 5
    setterNew = 6 //~ K06004 api-version-bare-implicit-receiver-write
}
