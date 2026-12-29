//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=baf8b42f1a69bb45 compiler.warn.ineffectual.serial.field.interface@5:45 compiler.warn.non.private.method.weaker.access@7:17 compiler.warn.non.private.method.weaker.access@9:17 compiler.warn.default.ineffective@11:27
import java.io.*;
interface S extends Serializable {
    public static final ObjectStreamField[] serialPersistentFields = {};
//                                          ^^^^^^^^^^^^^^^^^^^^^^ J31019 interface-serial-persistent-fields
    public void readObject(ObjectInputStream stream) throws IOException, ClassNotFoundException;
//              ^^^^^^^^^^ J31011 public-stream-method-in-interface
    public void writeObject(ObjectOutputStream stream) throws IOException;
//              ^^^^^^^^^^^ J31011 public-stream-method-in-interface
    default public Object readResolve() throws ObjectStreamException {
//                        ^^^^^^^^^^^ J31012 default-readresolve-in-interface
        return null;
    }
}
