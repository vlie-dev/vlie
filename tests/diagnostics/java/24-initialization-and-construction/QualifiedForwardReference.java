//! xlint: -XDuseBeforeDeclarationWarning
//! verdict: javac 27.0.1.1 accept h=da27baf6a60b4b50 compiler.warn.forward.ref@4:32 compiler.warn.self.ref@6:30 compiler.warn.forward.ref@8:21 compiler.warn.forward.ref@10:33 compiler.warn.forward.ref@12:55
class Settings {
    static int first = Settings.second;
//~^ J24012 static-field-read-before-its-declaration
    static int own = Settings.own + 1;
//~^ J24015 static-field-read-in-its-own-initializer
    int width = this.height;
//~^ J24012 instance-field-read-through-this
    static { int copy = Settings.later; }
//~^ J24012 static-initializer-reads-a-later-field
    static Runnable task = () -> { int seen = Settings.later; };
//~^ J24012 lambda-in-an-initializer
    int height;
    static int second;
    static int later;
}
