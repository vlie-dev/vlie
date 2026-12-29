//! verdict: kotlinc 2.4.20 reject h=48ff52854415b576 NULL_FOR_NONNULL_TYPE@4:12
//! tests: K12002 return-null-for-non-null-return-type
fun f(): String {
    return null
        // ^^^^ K12002
}
