//! expect: none
//! tests: K09014 nested-class-outer-parameter-name
class Failure : Exception()

class Outer<Failure> {
    class Nested {
        fun run() {
            try {
            } catch (e: Failure) {
            }
        }
    }
}
