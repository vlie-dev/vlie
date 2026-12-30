//! verdict: javac 27.0.1.1 reject h=076af4c50f2cd0ca compiler.err.method.does.not.override.superclass@3:5 compiler.err.method.does.not.override.superclass@15:5 compiler.err.method.does.not.override.superclass@31:5 compiler.err.method.does.not.override.superclass@46:5
interface Cloner {
    @Override
//  ^ J13012 interface-overrides-protected-object-method
    Object clone();

    @Override
    String toString();
}

interface Shape extends Comparable<Shape> {
    @Override
    int compareTo(Shape other);

    @Override
//  ^ J13012 interface-method-of-no-supertype
    void draw();
}

record Point(int x) {
    @Override
    public int x() {
        return x;
    }

    @Override
    public boolean equals(Object o) {
        return false;
    }

    @Override
//  ^ J13012 record-method-of-no-supertype
    public int y() {
        return 0;
    }
}

enum Color {
    RED;

    @Override
    public String toString() {
        return "red";
    }

    @Override
//  ^ J13012 enum-method-of-no-supertype
    String label() {
        return "";
    }
}
