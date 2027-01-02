//! tests: J28032 primitive-service-type
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=936f93021f18208e compiler.err.dc.service.not.found@7:4 compiler.err.dc.service.not.found@8:4

// ===== file: primservice/module-info.java =====
/** Module comment.
 * @uses int primitive uses target
 * @provides boolean primitive provides target
 * @uses java.lang.Runnable valid service target
 */
//~^^^^ J28032 primitive-service-type
//~^^^^ J28032 primitive-service-type
module primservice {}
