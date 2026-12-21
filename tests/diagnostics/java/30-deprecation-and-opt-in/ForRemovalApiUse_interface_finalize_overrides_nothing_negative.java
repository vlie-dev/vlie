//! tests: J30001 interface-finalize-overrides-nothing
//! expect: none
//! from: checkstyle InputNoFinalizeExtend
//! verdict: javac 25.0.5 accept h=f9c9d331f07683ac
interface WithFinalizer {
    void finalize();
}

interface Disposable extends WithFinalizer {
    @Override
    void finalize();
}
