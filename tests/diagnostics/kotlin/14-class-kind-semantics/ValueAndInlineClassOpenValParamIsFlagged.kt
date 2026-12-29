//! verdict: kotlinc 2.4.20 reject h=c9697610ff1b12a5 VALUE_CLASS_CONSTRUCTOR_NOT_FINAL_READ_ONLY_PARAMETER@2:17 VALUE_CLASS_CONSTRUCTOR_NOT_FINAL_READ_ONLY_PARAMETER@6:16
inline class A8(open val x: Int)
//~^ K14010

@JvmInline
value class V8(open val x: Int)
//~^ K14010
