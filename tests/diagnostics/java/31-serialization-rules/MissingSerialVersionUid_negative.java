//! tests: J31001 exempt-or-declared
//! expect: none
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=70f5c4588d7558a7
import java.io.Serializable;

class Declared implements Serializable {
    private static final long serialVersionUID = 1L;
}

enum Kind implements Serializable { A }

record Pair(int left) implements Serializable {}

interface Marker extends Serializable {}

class Holder {
    Serializable value = new Serializable() {};
}

class NotSerializable {}
