mixin Greeter {
  String greet(String name) {
    return 'hi ' + name;
  }
}

class Base {
  int value = 0;
}

class Child extends Base with Greeter {
  final int count = 1;

  String describe(int n) {
    final upper = greet('x').toUpperCase();
    return upper + n.toString();
  }
}

void main() {
  final child = Child();
  print(child.describe(1));
}
