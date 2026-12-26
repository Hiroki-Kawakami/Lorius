let photo = fun name => [
  { file = "%{name}.png" },
  { file = "%{name}@2x.png", scale = 2 },
]
in
{
  shore = photo "assets/images/shore",
  changing = import "images/changing.ncl",
}
