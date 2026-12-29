//! tests: K16001 object
interface Named
object Single : Named

class Wrapper : Single by Single
//~^ K16001
//~^^ K13014
