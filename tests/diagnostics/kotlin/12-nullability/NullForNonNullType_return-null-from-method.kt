//! verdict: kotlinc 2.4.20 reject h=c4e827ff6fe118db NULL_FOR_NONNULL_TYPE@5:16
//! tests: K12002 return-null-from-method
class A {
    fun h(): String {
        return null
            // ^^^^ K12002
    }
}
