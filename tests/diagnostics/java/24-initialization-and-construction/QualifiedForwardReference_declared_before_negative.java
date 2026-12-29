//! tests: J24012 field-declared-before-or-assigned
//! xlint: -XDuseBeforeDeclarationWarning
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a1f4f2be47fe7028
class Settings {
    static int first;
    static int second = Settings.first;
    int width = Settings.later;
    static int assigned = Settings.later = 3;
    Object anonymous = new Object() { int seen = Settings.this.height; };
    int height;
    static int later;
}
