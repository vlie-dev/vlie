//! tests: K16001 jdk-class
class Wrapper(list: java.util.ArrayList<String>) : java.util.ArrayList<String> by list //~ K16001
