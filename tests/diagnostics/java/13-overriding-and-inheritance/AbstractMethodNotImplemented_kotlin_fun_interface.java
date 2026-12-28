// ===== file: Plain.kt =====
fun interface Plain {
    fun run()
}
// ===== file: Use.java =====
class Missing implements Plain {} //~ J13008 kotlin-fun-interface
class Done implements Plain {
    public void run() {}
}
class Wrong extends Plain {} //~ J14030
