//! tests: J07009 field-of-this-assigned
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cc7f69e77dc9c391
class Holder {
    Holder next;
    int count;

    void reset() {
        this.next = null;
        Holder.this.count++;
        this.count += 1;
    }
}
