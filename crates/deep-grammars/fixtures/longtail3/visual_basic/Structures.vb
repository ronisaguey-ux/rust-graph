Imports System

Enum Level
    Low
    High
End Enum

Structure Point
    Public X As Integer
    Public Y As Integer
End Structure

Class Box
    Public Property Name As String
    End Property
End Class

Module Demo
    Sub Main()
        Dim p As Point
        p.X = 1
        Dim b As Box = New Box()
        With b
            Name = "box"
        End With
        Console.WriteLine(b.Name)
        Dim l As Level = Level.High
        Console.WriteLine(l)
    End Sub
End Module
