//! tests: J24012 no-compiler-argument
//! expect: none
//! options: -XDfind=diamond
//! verdict: javac 27.0.1.1 accept h=4e4e8bc670ca6d6b
class Settings {
    static int first = Settings.second;
    static int second = 2;
}
