//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=f0d093a5b6f70ea7 compiler.warn.ineffectual.extern.method.enum@7:17 compiler.warn.ineffectual.extern.method.enum@10:17 compiler.warn.ineffectual.externalizable.method.record@15:17 compiler.warn.ineffectual.externalizable.method.record@18:17
import java.io.*;
enum E implements Externalizable {
    INSTANCE;
    @Override
    public void writeExternal(ObjectOutput oo) { }
//              ^^^^^^^^^^^^^ J31008 externalizable-enum-methods
    @Override
    public void readExternal(ObjectInput oi) { }
//              ^^^^^^^^^^^^ J31008 externalizable-enum-methods
}
record R(int foo) implements Externalizable {
    @Override
    public void writeExternal(ObjectOutput oo) { }
//              ^^^^^^^^^^^^^ J31017 externalizable-record-methods
    @Override
    public void readExternal(ObjectInput oi) { }
//              ^^^^^^^^^^^^ J31017 externalizable-record-methods
}
