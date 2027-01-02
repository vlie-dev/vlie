//! tests: J31005 void-replacement
//! tests: J31005 type-variable-return
//! tests: J31006 type-variable-parameter
//! tests: J31010 type-variable-throws
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=fd45a4a785fa1aac compiler.warn.serial.method.unexpected.exception@10:18 compiler.warn.serial.method.unexpected.return.type@14:10 compiler.warn.serial.method.unexpected.return.type@16:26 compiler.warn.serial.method.parameter.type@21:49
import java.io.*;
class ReceiverHooks<E extends Exception> implements Serializable {
    private static final long serialVersionUID = 1;
    private void writeObject(ReceiverHooks<E> this, ObjectOutputStream stream) throws E {}
//~^ J31010 type-variable-throws
    private void readObject(ReceiverHooks<E> this, ObjectInputStream stream) {}
    private void readObjectNoData(ReceiverHooks<E> this) {}
    void readResolve() {}
//~^ J31005 void-replacement
    <T extends Object> T writeReplace() { return null; }
//~^ J31005 type-variable-return
}
class GenericStream implements Serializable {
    private static final long serialVersionUID = 1;
    private <S extends ObjectOutputStream> void writeObject(S stream) {}
//~^ J31006 type-variable-parameter
    private <E extends ObjectStreamException> Object readResolve() throws E { return null; }
}
