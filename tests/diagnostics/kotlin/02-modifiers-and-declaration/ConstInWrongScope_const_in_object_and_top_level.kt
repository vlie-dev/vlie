//! verdict: kotlinc 2.4.20 accept h=2bd765922b87bca6
//! tests: K02014 const-in-object-and-top-level
//! expect: none
const val TOP: Int = 1
object Constants {
    const val IN_OBJECT: Int = 2
}
class Holder {
    companion object {
        const val IN_COMPANION: Int = 3
    }
}
