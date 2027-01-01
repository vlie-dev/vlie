//! tests: J15017 without-warnings
//! expect: none
//! xlint: deprecation
//! options: -nowarn
//! verdict: javac 27.0.1.1 accept h=607fbda8e4157f39
// javac logs this warning as an ordinary one, which `-nowarn` drops,
// unlike a use of a deprecated API.
class Holder {
    void run(@Deprecated int p) {
        @Deprecated int local;
    }
}
