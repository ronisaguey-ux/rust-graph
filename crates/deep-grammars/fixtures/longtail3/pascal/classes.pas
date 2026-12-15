program ClassDemo;

type
  IShape = interface
    function Area: Integer;
  end;

  TShape = class(TObject)
  private
    FName: string;
  public
    constructor Create(const AName: string);
    function Area: Integer; virtual;
    property Name: string read FName write FName;
  end;

var
  Shape: TShape;

begin
  Shape := TShape.Create('box');
  WriteLn(Shape.Name);
end.
