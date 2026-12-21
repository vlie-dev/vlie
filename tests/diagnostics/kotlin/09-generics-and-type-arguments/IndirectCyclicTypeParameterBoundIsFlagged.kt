fun <T, U, V> f() where T : U, U : V, V : T = Unit
  // ^ K09009
     // ^ K09009
        // ^ K09009
