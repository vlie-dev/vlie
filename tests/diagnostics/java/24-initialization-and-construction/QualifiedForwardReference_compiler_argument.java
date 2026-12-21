//! tests: J24012 compiler-argument
//! options: -XDuseBeforeDeclarationWarning
//! verdict: javac 25.0.5 accept h=94200cedb3098141 compiler.warn.forward.ref@5:32
class Settings {
    static int first = Settings.second;
//~^ J24012 compiler-argument
    static int second = 2;
}
