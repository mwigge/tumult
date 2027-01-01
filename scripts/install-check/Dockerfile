# The images in which scripts/check-install.py starts the programs of a
# release. Nothing builds this file: it is the list of the images, one FROM
# for each distribution, where scripts/check-distributions.py and Dependabot
# read it. The name after AS is the name that the check prints.
FROM archlinux:base-20261227.0.654923@sha256:2ae190ae22928877ca9c8c3b6f4843db3462597fea2c376958402e05715f731c AS Arch
FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS Debian
FROM fedora:45@sha256:a7d72ba2745b100a3351087472e5ee7b2450af7cf331e7673007e3817612839c AS Fedora
FROM rockylinux/rockylinux:10.3@sha256:d24beedc58f79b9e0e9289fedaa4fcbcbe692b1438883a86f177fd7c51053ca8 AS Rocky
FROM alpine:3.25.1@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e AS Alpine
