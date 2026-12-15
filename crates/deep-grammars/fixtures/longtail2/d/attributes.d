module attributes;

import std.stdio;

struct Config
{
    @("uda") @property int count;

    pure nothrow int total() const
    {
        return count;
    }
}

@trusted void run(Config c) @safe
{
    writeln(c.total());
}
