//! verdict: kotlinc 2.5.0 reject h=6b9aac32eeb390b8 ONLY_ONE_CLASS_BOUND_ALLOWED@7:34 CONFLICTING_UPPER_BOUNDS@9:16 ONLY_ONE_CLASS_BOUND_ALLOWED@9:36 REPEATED_BOUND@11:36
//! tests: K09008 object-and-enum-bound
open class Base
enum class Kind { One }
object Single

class OfEnum<T : Kind> where T : Base
          // ^ K09008
class OfObject<T : Base> where T : Single
            // ^ K09008
class Repeated<T : Base> where T : Base
