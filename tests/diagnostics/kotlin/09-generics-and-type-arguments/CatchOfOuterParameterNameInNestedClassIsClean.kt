//! expect: none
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
