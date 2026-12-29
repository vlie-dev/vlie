//! tests: J31008 member-effective-in-record-or-externalizable
//! expect: none
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=29d9a435f46c98fb
import java.io.*;

record Pair(int a) implements Serializable {
    private static final long serialVersionUID = 1L;
    private Object writeReplace() { return this; }
    private Object readResolve() { return this; }
}
class Ext implements Externalizable {
    private static final long serialVersionUID = 1L;
    public Ext() {}
    public void writeExternal(ObjectOutput o) {}
    public void readExternal(ObjectInput i) {}
    private Object writeReplace() { return this; }
}
record Plain(int a) {
    private void writeObject(ObjectOutputStream s) {}
}
