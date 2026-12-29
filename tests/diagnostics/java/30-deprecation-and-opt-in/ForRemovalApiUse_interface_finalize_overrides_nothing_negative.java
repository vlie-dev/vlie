//! tests: J30001 interface-finalize-overrides-nothing
//! expect: none
//! from: checkstyle InputNoFinalizeExtend
//! verdict: javac 27.0.1.1 accept h=f9c9d331f07683ac
interface WithFinalizer {
    void finalize();
}

interface Disposable extends WithFinalizer {
    @Override
    void finalize();
}
