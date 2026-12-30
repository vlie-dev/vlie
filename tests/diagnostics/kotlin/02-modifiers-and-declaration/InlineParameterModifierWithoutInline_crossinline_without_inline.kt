//! verdict: kotlinc 2.4.20 reject h=69cdef8086eebe8e ILLEGAL_INLINE_PARAMETER_MODIFIER@3:18
class Scheduler {
    fun schedule(crossinline task: () -> Unit) {
              // ^^^^^^^^^^^ K02029 crossinline-without-inline
        task()
    }
}
