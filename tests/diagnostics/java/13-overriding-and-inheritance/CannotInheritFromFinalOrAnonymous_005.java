//! tests: J13011 qualified-non-final-nested-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4622df0ccd5f2d7a
class Base { static class Builder {} } class Outer { static final class Builder extends Base.Builder {} }
