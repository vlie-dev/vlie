//! tests: K06011 library-extension-other-extrema
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=98bf164648acdb0d
fun sequenceMax(): Double = sequenceOf(1.0, 2.0).max()
fun arrayMin(): Double = arrayOf(1.0, 2.0).min()
fun doubleArrayMaxOrNull(): Double? = doubleArrayOf(1.0, 2.0).maxOrNull()
fun setMinOrNull(): Int? = setOf(1, 2).minOrNull()

@OptIn(ExperimentalUnsignedTypes::class)
fun unsignedArrayMax(): ULong = ulongArrayOf(1uL, 2uL).max()
