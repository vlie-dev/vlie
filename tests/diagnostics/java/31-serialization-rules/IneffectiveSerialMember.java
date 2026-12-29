//! tests: J31008 member-ignored-by-enum-record-or-externalizable
//! tests: J31017 member-ignored-by-enum-record-or-externalizable
//! tests: J31018 member-ignored-by-enum-record-or-externalizable
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=a6316fdb168db3d9 compiler.warn.ineffectual.serial.field.enum@10:31 compiler.warn.ineffectual.serial.method.enum@12:18 compiler.warn.ineffectual.serial.method.enum@14:20 compiler.warn.ineffectual.serial.field.enum@16:46 compiler.warn.ineffectual.serial.method.record@20:18 compiler.warn.ineffectual.serial.field.record@22:46 compiler.warn.ineffectual.serial.method.externalizable@30:18 compiler.warn.ineffectual.serial.field.externalizable@32:46
import java.io.*;

enum Kind {
    A;
    private static final long serialVersionUID = 1L;
    //~^ J31008 member-ignored-by-enum-record-or-externalizable
    private void readObject(ObjectInputStream s) {}
    //~^ J31008 member-ignored-by-enum-record-or-externalizable
    private Object writeReplace() { return this; }
    //~^ J31008 member-ignored-by-enum-record-or-externalizable
    private static final ObjectStreamField[] serialPersistentFields = {};
    //~^ J31008 member-ignored-by-enum-record-or-externalizable
}
record Pair(int a) implements Serializable {
    private void writeObject(ObjectOutputStream s) {}
    //~^ J31017 member-ignored-by-enum-record-or-externalizable
    private static final ObjectStreamField[] serialPersistentFields = {};
    //~^ J31017 member-ignored-by-enum-record-or-externalizable
}
class Ext implements Externalizable {
    private static final long serialVersionUID = 1L;
    public Ext() {}
    public void writeExternal(ObjectOutput o) {}
    public void readExternal(ObjectInput i) {}
    private void writeObject(ObjectOutputStream s) {}
    //~^ J31018 member-ignored-by-enum-record-or-externalizable
    private static final ObjectStreamField[] serialPersistentFields = {};
    //~^ J31018 member-ignored-by-enum-record-or-externalizable
}
