//! tests: J33024 no-plugin-on-the-class-path
//! options: -Xplugin:MissingPlugin
//! compilation: J33024
//! verdict: javac 25.0.5 reject h=75eada10e34feb15 compiler.err.plugin.not.found@0:0
class MissingPluginUse {
}
