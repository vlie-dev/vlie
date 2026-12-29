//! verdict: kotlinc 2.4.20 reject h=4e3834720260b135 VALUE_CLASS_CONSTRUCTOR_NOT_FINAL_READ_ONLY_PARAMETER@2:17 VALUE_CLASS_CONSTRUCTOR_NOT_FINAL_READ_ONLY_PARAMETER@6:16
inline class A7(vararg val x: Int)
//~^ K14010

@JvmInline
value class V7(vararg val x: Int)
//~^ K14010
