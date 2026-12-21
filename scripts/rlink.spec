Name: rlink
Version: %{rlink_version}
Release: 1
Summary: Mount remote folders and share local folders over WebDAV
License: MIT
URL: https://github.com/Colzry/RLink
Requires: fuse3, xdg-utils, libxkbcommon, fontconfig, dejavu-sans-fonts
Recommends: gnome-keyring, xdg-desktop-portal
%global debug_package %{nil}
# Cargo strips the executable. Preserve identical bytes across all formats.
%global __os_install_post %{nil}

%description
RLink mounts WebDAV, SMB and FTP folders and shares local folders over WebDAV.

%install
mkdir -p "%{buildroot}"
cp -a "$RLINK_ROOT/usr" "%{buildroot}/"

%files
/usr/bin/rlink
/usr/share/applications/rlink.desktop
/usr/share/pixmaps/rlink.png
/usr/share/doc/rlink
