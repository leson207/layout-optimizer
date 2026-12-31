# Publishing kbopt on the AUR

You need an AUR account with your SSH public key in it, and `sudo pacman -S --needed base-devel git pacman-contrib`.

**1. Put the source online.** Create an empty public repository named `kbopt` first. Then, in the unzipped `kbopt` folder:

    git init -b main
    git add .
    git commit -m "kbopt 0.6.0"
    git tag v0.6.0
    git remote add origin <address of your repository>
    git push origin main v0.6.0

**2. Fill in the package.** Look at https://aur.archlinux.org/packages?K=kbopt first: the name must be free.

    git clone ssh://aur@aur.archlinux.org/kbopt.git ~/aur-kbopt
    cp packaging/aur/PKGBUILD packaging/aur/kbopt.install ~/aur-kbopt/
    cd ~/aur-kbopt

In `PKGBUILD`, replace `YOUR NAME <YOUR EMAIL>` (this will be public) and `OWNER`. Then:

    updpkgsums                          # downloads the source and fills in the checksum
    makepkg -si                         # builds, tests and installs it on your computer
    sudo systemctl enable --now kbopt@$USER
    kbopt status

**3. Push it** when that works:

    makepkg --printsrcinfo > .SRCINFO
    git add PKGBUILD .SRCINFO kbopt.install
    git commit -m "Initial release: kbopt 0.6.0"
    git push origin HEAD:master         # the AUR only takes the master branch

**Later versions:** change the version in `Cargo.toml`, run `cargo build`, commit, tag and push. In `~/aur-kbopt`, change `pkgver`, set `pkgrel=1`, and repeat from `updpkgsums`. Always renew `.SRCINFO`.
