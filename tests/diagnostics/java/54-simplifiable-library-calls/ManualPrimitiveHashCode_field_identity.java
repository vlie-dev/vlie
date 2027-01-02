//! enable: J54003
//! verdict: javac 27.0.1.1 accept h=638f0cac5d8c8933
class ManualPrimitiveHashCodeFieldIdentity {
    long value;
    volatile long volatileValue;

    int ownField() {
        return (int) (value ^ (this.value >>> 32)); //~ J54003 long-hash
    }

    int otherReceivers(ManualPrimitiveHashCodeFieldIdentity a, ManualPrimitiveHashCodeFieldIdentity b) {
        return (int) (a.value ^ (b.value >>> 32));
    }

    int shadowed(long value) {
        return (int) (value ^ (this.value >>> 32));
    }

    int volatileMixed() {
        return (int) (volatileValue ^ (this.volatileValue >>> 32));
    }

    int volatileSame() {
        return (int) (volatileValue ^ (volatileValue >>> 32));
    }
}
