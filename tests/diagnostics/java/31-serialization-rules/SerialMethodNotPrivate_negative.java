//! tests: J31003 private-or-any-access-method
//! expect: none
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=0222f197cb7f66bc
import java.io.*;

class Stream implements Serializable {
    private static final long serialVersionUID = 1L;
    private void writeObject(ObjectOutputStream s) throws IOException {}
    private void readObject(ObjectInputStream s) throws IOException, ClassNotFoundException {}
    private void readObjectNoData() {}
    public Object writeReplace() { return this; }
    protected Object readResolve() { return this; }
}
class Plain {
    public void writeObject(ObjectOutputStream s) {}
}
