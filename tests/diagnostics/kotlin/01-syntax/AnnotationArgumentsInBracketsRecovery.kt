//! language-version: 2.5
//! tests: K01048 fault-in-bracketed-annotation-arguments
//! verdict: kotlinc 2.5.0 reject h=92df4184663be967 SYNTAX@8:23 TOO_MANY_ARGUMENTS@8:24 INITIALIZER_TYPE_MISMATCH@10:19
// A fault in the arguments of an annotation in brackets stays in them.
@Target(AnnotationTarget.TYPE)
annotation class Level(val value: Int)

val faulty: @[Level (1 2)] Int = 1 //~ K01048 fault-in-bracketed-annotation-arguments
val sound: @[Level (1)] Int = 1
val after: String = 1 //~ K08001
