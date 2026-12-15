/* a test macro opens a block: TEST(Suite, Name) { ... } */
#define TEST(suite, name) void suite##_##name()

TEST(Vector, PushesBack)
{
    int values[4] = {0};
    values[0] = 1;
}

TEST(Vector, KeepsSize)
{
    int count = 3;
    count += 1;
}
