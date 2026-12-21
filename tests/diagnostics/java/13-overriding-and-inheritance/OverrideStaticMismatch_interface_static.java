//! verdict: javac 25.0.5 reject h=4f652750c0c02aff compiler.err.override.static(compiler.misc.clashes.with,-)@6:17
interface Shape {
    void draw();
}
interface Square extends Shape {
    static void draw() {}
    //~^ J13013 interface-static-method-clashes
}
