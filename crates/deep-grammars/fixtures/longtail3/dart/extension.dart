extension StringExt on String {
  int wordCount() {
    return this.split(' ').length;
  }
}

void main() {
  print('a b'.wordCount());
}
