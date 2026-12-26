// Shared by Finder's side and the small command.

/// What the phone never gets: what Finder and other programs of the Mac keep for themselves.
func isOfTheMac(_ name: String) -> Bool {
  name == ".DS_Store" || name == ".localized" || name == "Icon\r" || name.hasPrefix("._") || name.hasPrefix(".TemporaryItems") || name == ".Trashes"
}
