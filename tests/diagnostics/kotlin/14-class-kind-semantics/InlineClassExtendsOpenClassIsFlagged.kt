//! verdict: kotlinc 2.4.20 reject h=98404af224989a89 VALUE_CLASS_CANNOT_EXTEND_CLASSES@4:32
open class Base

inline class Sub(val x: Int) : Base()
//~^ K14026
