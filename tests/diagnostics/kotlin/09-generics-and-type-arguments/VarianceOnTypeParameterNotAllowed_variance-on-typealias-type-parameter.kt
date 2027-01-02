//! language-version: 2.5
//! verdict: kotlinc 2.5.0 reject h=0be800efa0b8a09d VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED@4:19 VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED@7:18 VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED@11:25
//! tests: K09004 variance-on-typealias-type-parameter
typealias OutList<out T> = List<T>
               // ^^^ K09004

typealias InComp<in T> = Comparable<T>
              // ^^ K09004

class Holder {
    typealias NestedOut<out T> = List<T>
                     // ^^^ K09004
}
