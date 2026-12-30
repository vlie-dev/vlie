//! verdict: kotlinc 2.4.20 accept h=293fc8fbb62d337e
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
