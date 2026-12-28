//! verdict: kotlinc 2.4.20 reject h=eeda2a19ebc58ee6 UNRESOLVED_REFERENCE@5:5 CANNOT_INFER_PARAMETER_TYPE@5:13 CANNOT_INFER_PARAMETER_TYPE@5:13 UNRESOLVED_REFERENCE@7:5 CANNOT_INFER_PARAMETER_TYPE@7:13 CANNOT_INFER_PARAMETER_TYPE@7:13 CANNOT_INFER_PARAMETER_TYPE@7:17 UNRESOLVED_REFERENCE@9:9
// A call on a receiver of unknown type names no callee, so no extension of its
// name is applied to it. Its lambda argument is still checked.
fun unknownReceiver() {
    missing.run()
//  ^^^^^^^ K06004
    missing.let {
//  ^^^^^^^ K06004
        alsoMissing()
//      ^^^^^^^^^^^ K06004
    }
}
