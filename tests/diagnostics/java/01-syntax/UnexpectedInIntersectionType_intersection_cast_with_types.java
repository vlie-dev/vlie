//! tests: J01063 intersection-cast-with-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0f05bacd01586b05
class Near { Object f(Object o) { return (Runnable & java.io.Serializable) o; } }
