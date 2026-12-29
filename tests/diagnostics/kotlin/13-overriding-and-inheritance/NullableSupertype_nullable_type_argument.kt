//! tests: K13013 nullable-type-argument
//! expect: none
interface Holder<T>

class Box : Holder<String?>
