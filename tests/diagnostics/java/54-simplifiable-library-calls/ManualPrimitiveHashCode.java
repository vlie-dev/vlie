//! enable: J54003
//! verdict: javac 27.0.1.1 accept h=836f5cfea0b9ed01
class ManualPrimitiveHashCode {
    long value;

    int local(long v) {
        return (int) (v ^ (v >>> 32)); //~ J54003 long-hash
    }

    int swapped(long v) {
        return (int) ((v >>> 32) ^ v); //~ J54003 long-hash
    }

    int field() {
        return (int) (value ^ (value >>> 32)); //~ J54003 long-hash
    }

    int qualified() {
        return (int) (this.value ^ (this.value >>> 32)); //~ J54003 long-hash
    }

    int combined(long v) {
        return 31 * 17 + (int) (v ^ (v >>> 32)); //~ J54003 long-hash
    }
}
