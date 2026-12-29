//! tests: J54003 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=428b90149096be1b
class ManualPrimitiveHashCode {
    int local(long v) {
        return (int) (v ^ (v >>> 32));
    }
}
