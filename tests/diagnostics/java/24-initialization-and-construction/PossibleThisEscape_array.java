//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=d835dfdf47841325 compiler.warn.possible.this.escape@15:22 compiler.warn.possible.this.escape@21:20 compiler.warn.possible.this.escape@28:19 compiler.warn.possible.this.escape@35:25 compiler.warn.possible.this.escape@41:18
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/ArrayBox.java =====
package p;

public class ArrayBox {
    public ArrayBox() {
        Object[] box = { this };
        Registry.add(box);
        //~^ J24011 array-holding-this
    }

    public ArrayBox(int n) {
        ArrayBox[] box = new ArrayBox[] { this };
        box[0].open();
        //~^ J24011 array-holding-this
    }

    public ArrayBox(long n) {
        ArrayBox[] box = { this };
        for (ArrayBox a : box) {
            a.open();
            //~^ J24011 array-holding-this
        }
    }

    public ArrayBox(short n) {
        Object[] box = { this };
        Registry.add(box[0]);
        //~^ J24011 array-holding-this
    }

    public ArrayBox(byte n) {
        Object[] box = { this };
        box.clone();
        //~^ J24011 array-holding-this
    }

    public ArrayBox(boolean b) {
        Object[] box = { this };
        int len = box.length;
        Object[] clean = { null };
        Registry.add(clean);
        Object[] assigned = new Object[1];
        assigned[0] = this;
        Registry.add(assigned);
    }

    public void open() {}
}
