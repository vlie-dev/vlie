//! tests: J31008 member-ignored-by-enum-record-or-externalizable
//! xlint: serial
//! verdict: javac 25.0.5 accept h=4f0603212de784c4 compiler.warn.ineffectual.serial.field.enum@8:31 compiler.warn.ineffectual.serial.method.enum@10:18 compiler.warn.ineffectual.serial.method.enum@12:20 compiler.warn.ineffectual.serial.field.enum@14:46 compiler.warn.ineffectual.serial.method.record@18:18 compiler.warn.ineffectual.serial.field.record@20:46 compiler.warn.ineffectual.serial.method.externalizable@28:18 compiler.warn.ineffectual.serial.field.externalizable@30:46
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
    //~^ J31008 member-ignored-by-enum-record-or-externalizable
    private static final ObjectStreamField[] serialPersistentFields = {};
    //~^ J31008 member-ignored-by-enum-record-or-externalizable
}
class Ext implements Externalizable {
    private static final long serialVersionUID = 1L;
    public Ext() {}
    public void writeExternal(ObjectOutput o) {}
    public void readExternal(ObjectInput i) {}
    private void writeObject(ObjectOutputStream s) {}
    //~^ J31008 member-ignored-by-enum-record-or-externalizable
    private static final ObjectStreamField[] serialPersistentFields = {};
    //~^ J31008 member-ignored-by-enum-record-or-externalizable
}
